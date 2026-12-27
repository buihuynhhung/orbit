//! Two sibling slots keep a failed download separate from the last published
//! bundle. Only the tiny active marker is replaced, on the same volume.
use crate::model_catalog::{Asset, Model};
use orbit_core::recognition::ModelReadiness;
use orbit_providers::CancellationToken;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

// Inspect each component below the application data directory, including
// dangling links. Windows junctions are reparse points too.
fn entry(path: &Path, directory: bool) -> io::Result<Option<fs::Metadata>> {
    let metadata = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid());
        }
    }
    if (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) {
        return Err(invalid());
    }
    Ok(Some(metadata))
}

fn directory(root: &Path, model: &Model, create: bool) -> io::Result<Option<PathBuf>> {
    if !model.valid() || entry(root, true)?.is_none() {
        return Err(invalid());
    }
    let mut dir = root.to_owned();
    for component in ["speech-models", model.id] {
        dir.push(component);
        if entry(&dir, true)?.is_none() {
            if !create {
                return Ok(None);
            }
            fs::create_dir(&dir)?;
        }
    }
    Ok(Some(dir))
}

fn lock_for_mutation(dir: &Path) -> io::Result<File> {
    let path = dir.join("lock");
    entry(&path, false)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.try_lock()?;
    // Refuse a redirected slot before contacting the source or unpublishing
    // an existing bundle. Cleanup also checks each entry before removing it.
    entry(&dir.join("active"), false)?;
    entry(&dir.join("pending"), false)?;
    for slot in [dir.join("a"), dir.join("b")] {
        if entry(&slot, true)?.is_some() {
            for item in fs::read_dir(slot)? {
                entry(&item?.path(), false)?;
            }
        }
    }
    Ok(file)
}

fn active(dir: &Path) -> io::Result<Option<(u32, &'static str)>> {
    let path = dir.join("active");
    match entry(&path, false)? {
        None => return Ok(None),
        Some(meta) if meta.len() > 12 => return Err(invalid()),
        _ => {}
    }
    let mut marker = String::new();
    File::open(path)?.take(16).read_to_string(&mut marker)?;
    let (version, slot) = marker.split_once(' ').ok_or_else(invalid)?;
    let slot = match slot {
        "a" => "a",
        "b" => "b",
        _ => return Err(invalid()),
    };
    Ok(Some((version.parse().map_err(|_| invalid())?, slot)))
}

fn check_cancel(cancel: &CancellationToken) -> io::Result<()> {
    if cancel.is_cancelled() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(())
}

fn verify(slot: &Path, model: &Model, cancel: &CancellationToken) -> io::Result<()> {
    entry(slot, true)?.ok_or_else(invalid)?;
    let mut buffer = [0u8; 64 * 1024];
    for asset in model.files {
        let path = slot.join(asset.name);
        if entry(&path, false)?.ok_or_else(invalid)?.len() != asset.bytes {
            return Err(invalid());
        }
        let mut file = File::open(path)?;
        let mut hash = Sha256::new();
        loop {
            check_cancel(cancel)?;
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
        }
        if format!("{:x}", hash.finalize()) != asset.sha256 {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(crate) fn inspect(root: &Path, model: &Model) -> ModelReadiness {
    use ModelReadiness::*;
    let dir = match directory(root, model, false) {
        Ok(Some(dir)) => dir,
        Ok(None) => return Missing,
        Err(_) => return Damaged,
    };
    match active(&dir) {
        // Removal unpublishes first. Keep Remove available if any cleanup
        // failed or staging was interrupted. The persistent lock is harmless.
        Ok(None) => {
            if ["a", "b", "pending"]
                .iter()
                .all(|name| matches!(entry(&dir.join(name), *name != "pending"), Ok(None)))
            {
                Missing
            } else {
                Damaged
            }
        }
        Ok(Some((version, _))) if version != model.version => Incompatible,
        Ok(Some((_, slot)))
            if verify(&dir.join(slot), model, &CancellationToken::new()).is_ok() =>
        {
            Ready
        }
        _ => Damaged,
    }
}

fn unlink(path: &Path) -> io::Result<()> {
    if entry(path, false)?.is_some() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn clear_slot(slot: &Path) -> io::Result<()> {
    if entry(slot, true)?.is_some() {
        // Slots contain only flat files, even across catalog revisions.
        for item in fs::read_dir(slot)? {
            unlink(&item?.path())?;
        }
        fs::remove_dir(slot)?;
    }
    Ok(())
}

pub(crate) fn install(
    root: &Path,
    model: &Model,
    cancel: &CancellationToken,
    mut fetch: impl FnMut(&Asset, &mut File) -> io::Result<()>,
) -> io::Result<()> {
    check_cancel(cancel)?;
    let dir = directory(root, model, true)?.ok_or_else(invalid)?;
    let _lock = lock_for_mutation(&dir)?;
    let marker = dir.join("active");
    let previous = match active(&dir) {
        Ok(value) => value,
        // A malformed marker cannot reference a usable installation.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => None,
        Err(e) => return Err(e),
    };
    let next = if matches!(previous, Some((_, "a"))) {
        "b"
    } else {
        "a"
    };
    let stage = dir.join(next);
    let pending = dir.join("pending");
    unlink(&pending)?;
    clear_slot(&stage)?;
    fs::create_dir(&stage)?;
    let result = (|| {
        for asset in model.files {
            check_cancel(cancel)?;
            let mut file = File::create_new(stage.join(asset.name))?;
            fetch(asset, &mut file)?;
            file.sync_all()?;
        }
        verify(&stage, model, cancel)?;
        let mut file = File::create_new(&pending)?;
        write!(file, "{} {next}", model.version)?;
        file.sync_all()?;
        drop(file);
        check_cancel(cancel)?;
        fs::rename(&pending, marker)
    })();
    if result.is_err() {
        let _ = unlink(&pending);
        let _ = clear_slot(&stage);
    } else if let Some((_, old)) = previous {
        let _ = clear_slot(&dir.join(old));
    }
    result
}

/// Fast metadata-only preflight for the UI thread: true if an active marker
/// for `model.version` exists under a non-linked slot. Full SHA-256 verification
/// and shared usage locking happen on the blocking worker via `acquire_verified`.
pub(crate) fn has_active_version(root: &Path, model: &Model) -> bool {
    let Ok(Some(dir)) = directory(root, model, false) else {
        return false;
    };
    let Ok(Some((version, slot))) = active(&dir) else {
        return false;
    };
    if version != model.version {
        return false;
    }
    let slot_dir = dir.join(slot);
    if !matches!(entry(&slot_dir, true), Ok(Some(_))) {
        return false;
    }
    model
        .files
        .iter()
        .all(|asset| matches!(entry(&slot_dir.join(asset.name), false), Ok(Some(m)) if m.len() == asset.bytes))
}

pub(crate) struct ModelLease {
    _lock: File,
    pub(crate) paths: Vec<PathBuf>,
}

/// Verify the active bundle and hold a shared OS file lock on the model
/// directory so concurrent removal or reinstall cannot mutate files mid-run.
pub(crate) fn acquire_verified(
    root: &Path,
    model: &Model,
    cancel: &CancellationToken,
) -> io::Result<ModelLease> {
    check_cancel(cancel)?;
    let dir = directory(root, model, false)?.ok_or_else(invalid)?;
    let lock_path = dir.join("lock");
    entry(&lock_path, false)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)?;
    lock.try_lock_shared()?;
    let Some((version, slot)) = active(&dir)? else {
        return Err(invalid());
    };
    if version != model.version {
        return Err(invalid());
    }
    let slot_dir = dir.join(slot);
    verify(&slot_dir, model, cancel)?;
    let paths = model
        .files
        .iter()
        .map(|asset| slot_dir.join(asset.name))
        .collect();
    Ok(ModelLease { _lock: lock, paths })
}

pub(crate) fn remove(root: &Path, model: &Model) -> io::Result<()> {
    let Some(dir) = directory(root, model, false)? else {
        return Ok(());
    };
    let _lock = lock_for_mutation(&dir)?;
    unlink(&dir.join("active"))?;
    unlink(&dir.join("pending"))?;
    clear_slot(&dir.join("a"))?;
    clear_slot(&dir.join("b"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::recoverable::Temp;
    use ModelReadiness::*;

    const ASSET: Asset = Asset {
        name: "encoder.bin",
        url: "https://models.example.org/encoder.bin",
        bytes: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };
    const MODEL: Model = Model {
        id: "synthetic",
        version: 1,
        files: &[
            ASSET,
            Asset {
                name: "decoder.bin",
                url: "https://models.example.org/decoder.bin",
                ..ASSET
            },
        ],
        languages: "vi,en",
        license: "MIT",
    };

    fn valid(_: &Asset, file: &mut File) -> io::Result<()> {
        file.write_all(b"abc")
    }

    #[test]
    fn unpublished_files_remain_removable_after_restart() {
        let tmp = Temp::new();
        let root = &tmp.0.dir;
        let dir = root.join("speech-models/synthetic");
        for path in ["pending", "a/encoder.bin", "b/decoder.bin"] {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, b"abc").unwrap();
            assert_eq!(inspect(root, &MODEL), Damaged, "{path}");
            remove(root, &MODEL).unwrap();
            assert!(!file.exists());
            assert_eq!(inspect(root, &MODEL), Missing);
        }
    }

    #[cfg(windows)]
    #[test]
    fn locked_asset_can_be_removed_again_without_downloading() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = Temp::new();
        let root = &tmp.0.dir;
        install(root, &MODEL, &CancellationToken::new(), valid).unwrap();
        let path = root.join("speech-models/synthetic/a/encoder.bin");
        let held = File::options()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let result = remove(root, &MODEL);
        drop(held);
        assert!(result.is_err());
        assert!(path.exists());
        assert_eq!(inspect(root, &MODEL), Damaged);
        remove(root, &MODEL).unwrap();
        assert!(!path.exists());
        assert_eq!(inspect(root, &MODEL), Missing);
    }

    #[test]
    fn both_layouts_reverify_every_file_after_restart_and_repair() {
        let tmp = Temp::new();
        for layout in ["installed", "portable/data"] {
            let root = tmp.0.dir.join(layout);
            fs::create_dir_all(&root).unwrap();
            let token = CancellationToken::new();
            assert_eq!(inspect(&root, &MODEL), Missing);
            install(&root, &MODEL, &token, valid).unwrap();
            let restart = tmp.0.dir.join(layout);
            assert_eq!(inspect(&restart, &MODEL), Ready);
            let dir = root.join("speech-models/synthetic");
            fs::write(dir.join("a/decoder.bin"), b"bad").unwrap();
            assert_eq!(inspect(&restart, &MODEL), Damaged);
            install(&restart, &MODEL, &token, valid).unwrap();
            assert_eq!(inspect(&root, &MODEL), Ready);
            remove(&root, &MODEL).unwrap();
            assert_eq!(inspect(&restart, &MODEL), Missing);
            assert!(!dir.join("a/encoder.bin").exists());
            assert!(!dir.join("b/encoder.bin").exists());
        }
    }

    #[test]
    fn failed_updates_never_publish_and_retry_reclaims_interrupted_stage() {
        let tmp = Temp::new();
        let root = &tmp.0.dir;
        let next = Model {
            version: 2,
            ..MODEL
        };
        install(root, &MODEL, &CancellationToken::new(), valid).unwrap();
        let dir = root.join("speech-models/synthetic");
        fs::create_dir(dir.join("b")).unwrap();
        fs::write(dir.join("b/encoder.bin"), b"a").unwrap();
        fs::write(dir.join("pending"), b"2 b").unwrap();
        assert_eq!(inspect(root, &MODEL), Ready);
        assert_eq!(inspect(root, &next), Incompatible);
        for mode in ["cancel", "full", "digest", "short", "long", "interrupted"] {
            let token = CancellationToken::new();
            assert!(
                install(root, &next, &token, |part, file| {
                    if part.name == "encoder.bin" {
                        return valid(part, file);
                    }
                    match mode {
                        "cancel" => {
                            token.cancel();
                            valid(part, file)
                        }
                        "full" => Err(io::ErrorKind::StorageFull.into()),
                        "digest" => file.write_all(b"xyz"),
                        "short" => file.write_all(b"x"),
                        "long" => file.write_all(b"abcd"),
                        _ => Err(io::ErrorKind::UnexpectedEof.into()),
                    }
                })
                .is_err(),
                "{mode}"
            );
            assert_eq!(inspect(root, &MODEL), Ready);
            assert!(!dir.join("b").exists());
            assert!(!dir.join("pending").exists());
        }
        install(root, &next, &CancellationToken::new(), valid).unwrap();
        assert_eq!(inspect(root, &next), Ready);
    }

    #[test]
    fn missing_asset_and_invalid_marker_are_damaged_and_repairable() {
        let tmp = Temp::new();
        let root = &tmp.0.dir;
        let token = CancellationToken::new();
        install(root, &MODEL, &token, valid).unwrap();
        let dir = root.join("speech-models/synthetic");
        fs::remove_file(dir.join("a/decoder.bin")).unwrap();
        assert_eq!(inspect(root, &MODEL), Damaged);
        fs::write(dir.join("active"), b"1 ../../other").unwrap();
        assert_eq!(inspect(root, &MODEL), Damaged);
        install(root, &MODEL, &token, valid).unwrap();
        assert_eq!(inspect(root, &MODEL), Ready);
        let lock = File::open(dir.join("lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(remove(root, &MODEL).is_err());
        assert!(install(root, &MODEL, &token, |_, _| panic!("busy")).is_err());
        assert_eq!(inspect(root, &MODEL), Ready);
    }

    #[test]
    fn rejects_escapes_and_linked_storage() {
        let tmp = Temp::new();
        let root = &tmp.0.dir;
        let token = CancellationToken::new();
        let bad = Model {
            id: "../escape",
            ..MODEL
        };
        assert!(install(root, &bad, &token, |_, _| panic!("fetch")).is_err());
        assert!(remove(root, &bad).is_err());
        let outside = root.join("other");
        fs::create_dir(&outside).unwrap();
        link_dir(root, "speech-models");
        assert!(install(root, &MODEL, &token, |_, _| panic!("fetch")).is_err());
        assert!(remove(root, &MODEL).is_err());
        assert_eq!(inspect(root, &MODEL), Damaged);
        assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    }

    #[test]
    fn linked_slot_is_rejected_before_fetch_or_changing_the_marker() {
        let tmp = Temp::new();
        let root = &tmp.0.dir;
        let dir = root.join("speech-models/synthetic");
        fs::create_dir_all(dir.join("other")).unwrap();
        fs::write(dir.join("other/encoder.bin"), b"abc").unwrap();
        fs::write(dir.join("active"), b"1 a").unwrap();
        link_dir(&dir, "a");
        assert_eq!(inspect(root, &MODEL), Damaged);
        assert!(
            install(root, &MODEL, &CancellationToken::new(), |_, _| panic!(
                "fetch"
            ))
            .is_err()
        );
        assert!(remove(root, &MODEL).is_err());
        assert_eq!(fs::read(dir.join("active")).unwrap(), b"1 a");
        assert_eq!(fs::read(dir.join("other/encoder.bin")).unwrap(), b"abc");
    }

    #[test]
    fn verified_lease_blocks_mutation_until_released_and_rejects_tampered_files() {
        let tmp = Temp::new();
        let root = &tmp.0.dir;
        let token = CancellationToken::new();
        install(root, &MODEL, &token, valid).unwrap();
        let lease = acquire_verified(root, &MODEL, &token).unwrap();
        assert_eq!(lease.paths.len(), 2);
        assert!(lease.paths[0].ends_with("encoder.bin"));
        // Active lease holds a shared lock, blocking removal and reinstall.
        assert!(remove(root, &MODEL).is_err());
        assert!(install(root, &MODEL, &token, |_, _| panic!("busy")).is_err());
        drop(lease);
        // Releasing the lease allows mutation again, and tampered files fail verification.
        let dir = root.join("speech-models/synthetic");
        fs::write(dir.join("a/decoder.bin"), b"bad").unwrap();
        assert!(acquire_verified(root, &MODEL, &token).is_err());
        remove(root, &MODEL).unwrap();
        assert_eq!(inspect(root, &MODEL), Missing);
    }

    fn link_dir(root: &Path, name: &str) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("other"), root.join(name)).unwrap();
        #[cfg(windows)]
        {
            // Windows allows directory junctions without the symlink privilege.
            let output = std::process::Command::new("cmd.exe")
                .current_dir(root)
                .args(["/d", "/c", "mklink", "/J", name, "other"])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
