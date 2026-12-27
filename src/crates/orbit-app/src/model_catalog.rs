//! The release catalog is compiled into the app. Never accept URLs or paths from IPC.
use orbit_core::recognition::ModelReadiness;
use orbit_providers::CancellationToken;
use serde_json::{json, Value};
use std::io::{self, Write};
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Asset {
    pub name: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Model {
    pub id: &'static str,
    pub version: u32,
    pub files: &'static [Asset],
    pub languages: &'static str,
    pub license: &'static str,
}

const WHISPER_SMALL_Q5_1_FILES: &[Asset] = &[Asset {
    name: "ggml-small-q5_1.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
    bytes: 190_085_487,
    sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
}];

// OV-01 approved production catalog.
pub(crate) const CATALOG: &[Model] = &[Model {
    id: orbit_core::recognition::DEFAULT_MODEL_ID,
    version: 1,
    files: WHISPER_SMALL_Q5_1_FILES,
    languages: "vi, en, multilingual",
    license: "MIT",
}];

fn safe_name(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !base.is_empty()
        && !name.ends_with('.')
        && name.len() <= 120
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit())
}
fn origin(file: &Asset) -> Option<String> {
    let u = reqwest::Url::parse(file.url).ok()?;
    (u.scheme() == "https"
        && u.host_str().is_some()
        && u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none()
        && u.query().is_none())
    .then(|| u.origin().ascii_serialization())
}
fn valid_files(files: &[Asset]) -> bool {
    let Some(source) = files.first().and_then(origin) else {
        return false;
    };
    let mut total = 0u64;
    files.iter().enumerate().all(|(i, f)| {
        let Some(next) = total.checked_add(f.bytes) else {
            return false;
        };
        total = next;
        f.bytes > 0
            && origin(f).as_ref() == Some(&source)
            && safe_name(f.name)
            && !files[..i]
                .iter()
                .any(|other| other.name.eq_ignore_ascii_case(f.name))
            && f.sha256.len() == 64
            && f.sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
impl Model {
    pub fn valid(&self) -> bool {
        orbit_core::recognition::valid_model_id(self.id)
            && self.version > 0
            && !self.languages.trim().is_empty()
            && !self.license.trim().is_empty()
            && valid_files(self.files)
    }
}
fn approved(catalog: &[Model]) -> impl Iterator<Item = &Model> {
    catalog
        .iter()
        .filter(|m| m.valid() && catalog.iter().filter(|n| n.id == m.id).count() == 1)
}
pub(crate) fn approved_ids(catalog: &[Model]) -> Vec<&'static str> {
    approved(catalog).map(|m| m.id).collect()
}
pub(crate) fn find(catalog: &[Model], id: &str) -> Option<Model> {
    approved(catalog).find(|m| m.id == id).copied()
}
pub(crate) fn request<'a>(catalog: &[Model], args: &'a Value) -> Option<(&'a str, Model)> {
    let [cmd, id, version] = args.as_array()?.as_slice() else {
        return None;
    };
    let cmd = cmd.as_str()?;
    if !matches!(
        cmd,
        "download" | "retry" | "cancel" | "remove" | "remove-selected" | "select"
    ) {
        return None;
    }
    let m = approved(catalog).find(|m| id == m.id && version.as_u64() == Some(m.version.into()))?;
    Some((cmd, *m))
}
pub(crate) fn can_remove(cmd: &str, selected: bool, replacement: bool, busy: bool) -> bool {
    !busy
        && matches!(
            (cmd, selected, replacement),
            ("remove", false, _) | ("remove-selected", true, false)
        )
}
fn acceptable(status: u16, length: Option<u64>, expected: u64) -> bool {
    status == 200 && length.is_none_or(|n| n == expected)
}
fn append(out: &mut impl Write, left: &mut u64, chunk: &[u8]) -> io::Result<()> {
    *left = left
        .checked_sub(chunk.len() as u64)
        .ok_or(io::ErrorKind::InvalidData)?;
    out.write_all(chunk)
}

pub enum ScanPurpose {
    Settings(u64),
    Status(u64),
    Action(u64, Value),
    Finished(DownloadOutcome),
    Removed(bool),
}

#[derive(Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    Installed,
    Cancelled,
    Failed,
}

impl DownloadOutcome {
    pub fn from_result(result: io::Result<()>, cancel: &CancellationToken) -> Self {
        match result {
            Ok(()) => Self::Installed,
            Err(e) if e.kind() == io::ErrorKind::Interrupted && cancel.is_cancelled() => {
                Self::Cancelled
            }
            Err(_) => Self::Failed,
        }
    }
}

pub(crate) struct Download {
    pub id: &'static str,
    pub cancel: CancellationToken,
    pub cancel_reply: Option<crate::settings_ipc::Reply>,
}

pub type States = Vec<(&'static str, ModelReadiness)>;

/// Polls need no Settings, credentials or history. While a mutation is in
/// progress its final scan is still pending, so avoid hashing files again.
pub(crate) fn status_reply(args: &Value, busy: bool, empty: bool) -> Option<Value> {
    if !args.as_array().is_some_and(Vec::is_empty) {
        Some(json!({"ok": false}))
    } else if busy {
        Some(json!({"busy": true}))
    } else if empty {
        Some(json!({"statuses": {}}))
    } else {
        None
    }
}

pub(crate) fn status_payload(states: &States) -> Value {
    let statuses: serde_json::Map<String, Value> = states
        .iter()
        .map(|(id, status)| (id.to_string(), json!(status)))
        .collect();
    json!({"statuses": statuses})
}

pub(crate) fn scan(root: &Path) -> States {
    approved(CATALOG)
        .map(|m| (m.id, crate::model_store::inspect(root, m)))
        .collect()
}

pub(crate) fn entries(
    catalog: &[Model],
    states: &States,
    selected: &str,
    installing: Option<&str>,
) -> Vec<Value> {
    approved(catalog)
        .map(|m| {
            let bytes: u64 = m.files.iter().map(|f| f.bytes).sum();
            let status = if installing == Some(m.id) {
                ModelReadiness::Installing
            } else {
                states
                    .iter()
                    .find(|s| s.0 == m.id)
                    .map_or(ModelReadiness::Damaged, |s| s.1)
            };
            json!({
                "id": m.id, "version": m.version, "source": origin(&m.files[0]),
                "bytes": bytes, "diskBytes": bytes, "languages": m.languages,
                "license": m.license, "selected": m.id == selected, "status": status
            })
        })
        .collect()
}

async fn stream(
    request: reqwest::RequestBuilder,
    bytes: u64,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut response = request.send().await.map_err(io::Error::other)?;
    if !acceptable(response.status().as_u16(), response.content_length(), bytes) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut left = bytes;
    while let Some(chunk) = response.chunk().await.map_err(io::Error::other)? {
        append(out, &mut left, &chunk)?;
    }
    if left != 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

fn client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(1800))
}
pub(crate) fn download(root: &Path, model: &Model, cancel: &CancellationToken) -> io::Result<()> {
    let client = client_builder()
        .https_only(true)
        .build()
        .map_err(io::Error::other)?;
    crate::model_store::install(root, model, cancel, |asset, out| {
        tokio::runtime::Handle::current().block_on(async {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(io::ErrorKind::Interrupted.into()),
                result = stream(client.get(asset.url), asset.bytes, out) => result,
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: Asset = Asset {
        name: "a.bin",
        url: "https://models.example.org/a.bin",
        bytes: 3,
        sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    };
    const M: Model = Model {
        id: "synthetic",
        version: 1,
        files: &[FILE],
        languages: "vi,en",
        license: "MIT",
    };
    #[test]
    fn status_poll_accepts_no_arguments_and_only_returns_readiness() {
        for args in [
            json!(null),
            json!({}),
            json!(["synthetic"]),
            json!([{"url":"ignored"}]),
        ] {
            assert_eq!(status_reply(&args, true, false), Some(json!({"ok":false})));
        }
        let args = json!([]);
        assert_eq!(
            status_reply(&args, false, true),
            Some(json!({"statuses":{}}))
        );
        assert_eq!(status_reply(&args, true, false), Some(json!({"busy":true})));
        assert_eq!(status_reply(&args, false, false), None);
        assert_eq!(
            status_payload(&vec![("synthetic", ModelReadiness::Ready)]),
            json!({"statuses":{"synthetic":"ready"}})
        );
    }

    #[test]
    fn settings_expose_only_approved_display_metadata() {
        let states = vec![(M.id, ModelReadiness::Ready)];
        let rows = entries(&[M], &states, M.id, None);
        assert_eq!(
            rows,
            vec![json!({
                "id":"synthetic","version":1,"source":"https://models.example.org",
                "bytes":3,"diskBytes":3,"languages":"vi,en","license":"MIT","selected":true,"status":"ready"
            })]
        );
        assert_eq!(
            entries(&[M], &states, M.id, Some(M.id))[0]["status"],
            "installing"
        );
        assert!(entries(&[M, M], &states, M.id, None).is_empty());
    }
    #[test]
    fn only_exact_approved_requests() {
        assert!(M.valid());
        assert!(request(&[M], &json!(["download", "synthetic", 1])).is_some());
        for a in [
            json!(["download", "synthetic", 2]),
            json!(["download", "synthetic", 1, "url"]),
            json!(["download", "../synthetic", 1]),
            json!(["auto", "synthetic", 1]),
        ] {
            assert!(request(&[M], &a).is_none());
        }
        assert!(!CATALOG.is_empty());
        assert_eq!(approved_ids(CATALOG).len(), CATALOG.len());
        assert!(find(CATALOG, orbit_core::recognition::DEFAULT_MODEL_ID).is_some());
    }
    #[test]
    fn reject_ambiguous_or_unsafe_files() {
        for files in [
            &[Asset {
                name: "../a",
                ..FILE
            }][..],
            &[Asset {
                name: "NUL.bin",
                ..FILE
            }],
            &[Asset {
                url: "http://models.example.org",
                ..FILE
            }],
            &[
                FILE,
                Asset {
                    name: "A.bin",
                    ..FILE
                },
            ],
            &[Asset { bytes: 0, ..FILE }],
            &[Asset {
                sha256: "x",
                ..FILE
            }],
        ] {
            assert!(!valid_files(files));
        }
    }
    #[test]
    fn late_cancel_does_not_mask_failure_or_success() {
        use DownloadOutcome::*;
        let token = CancellationToken::new();
        let interrupted = || Err(io::ErrorKind::Interrupted.into());
        assert_eq!(DownloadOutcome::from_result(interrupted(), &token), Failed);
        token.cancel();
        assert_eq!(
            DownloadOutcome::from_result(interrupted(), &token),
            Cancelled
        );
        assert_eq!(
            DownloadOutcome::from_result(Err(io::ErrorKind::StorageFull.into()), &token),
            Failed
        );
        assert_eq!(DownloadOutcome::from_result(Ok(()), &token), Installed);
    }

    #[test]
    fn removal_requires_idle_and_explicit_choice() {
        assert!(!can_remove("remove", true, false, false));
        assert!(!can_remove("remove-selected", true, true, false));
        assert!(!can_remove("remove-selected", true, false, true));
        assert!(can_remove("remove-selected", true, false, false));
        assert!(can_remove("remove", false, true, false));
    }
    #[test]
    fn redirects_and_oversize_are_rejected() {
        assert!(!acceptable(302, Some(3), 3));
        assert!(!acceptable(200, Some(4), 3));
        assert!(acceptable(200, None, 3));
        let mut out = Vec::new();
        assert!(append(&mut out, &mut 3, b"abcd").is_err());
        assert!(out.is_empty());
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    use std::{io::Read, net::TcpListener};
    #[tokio::test]
    async fn anonymous_stream_never_follows_redirects_or_writes_excess() {
        for (response, success) in [
            ("200 OK\r\nContent-Length: 3\r\n\r\nabc", true),
            ("200 OK\r\n\r\nab", false),
            (
                "200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nabcd\r\n0\r\n\r\n",
                false,
            ),
            (
                "302 Found\r\nLocation: /other\r\nContent-Length: 0\r\n\r\n",
                false,
            ),
        ] {
            let listener = TcpListener::bind("[::1]:0")
                .or_else(|_| TcpListener::bind("127.0.0.1:0"))
                .unwrap();
            let addr = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                let mut bytes = [0; 4096];
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut len = 0;
                while !bytes[..len].ends_with(b"\r\n\r\n") {
                    let n = socket.read(&mut bytes[len..]).unwrap();
                    assert!(n > 0);
                    len += n;
                }
                let request = String::from_utf8_lossy(&bytes[..len]).to_ascii_lowercase();
                assert!(request.starts_with("get /asset http/1.1"));
                for header in ["authorization:", "cookie:", "api-key:"] {
                    assert!(!request.contains(header));
                }
                write!(socket, "HTTP/1.1 {response}").unwrap();
                socket.shutdown(std::net::Shutdown::Write).unwrap();
                let _ = socket.read(&mut bytes);
            });
            let client = client_builder().no_proxy().build().unwrap();
            let mut out = Vec::new();
            let result = stream(client.get(format!("http://{addr}/asset")), 3, &mut out).await;
            server.join().unwrap();
            assert_eq!(result.is_ok(), success);
            assert!(out.len() <= 3);
            if success {
                assert_eq!(out, b"abc")
            }
            if response.starts_with("302") {
                assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData)
            }
        }
    }
    #[test]
    fn replies_are_bound_to_the_original_settings_window() {
        use crate::settings_ipc::reply_id;
        assert_eq!(reply_id((3, 1), 4), None);
        assert_eq!(reply_id((4, 1), 4), Some(1));
    }
}
