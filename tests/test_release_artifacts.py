"""Synthetic files exercise the release inventory independently of native packagers."""
import hashlib
from pathlib import Path
import tarfile
import tempfile
from unittest.mock import patch
import unittest
import zipfile

from scripts import verify_release as release


VERSION = "1.2.3"


class ArtifactTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.dist = self.root / "dist"
        self.raw = self.root / "raw"
        for group in release.GROUPS:
            folder = self.raw / group
            folder.mkdir(parents=True)
            for name in release.names(group, VERSION):
                (folder / name).write_bytes(name.encode())
            release.manifest(folder, release.names(group, VERSION))

    def test_twelve_assets_and_independent_checksums(self):
        release.assemble(self.raw, self.dist, VERSION)
        self.assertEqual(len(list(self.dist.iterdir())), 13)
        lines = (self.dist / "SHA256SUMS").read_text().splitlines()
        self.assertEqual(len(lines), 12)
        for line in lines:
            digest, name = line.split("  ")
            self.assertEqual(digest, hashlib.sha256((self.dist / name).read_bytes()).hexdigest())
        release.check(self.dist, VERSION)
        with self.assertRaises(ValueError):
            release.check(self.dist, "1.2.4")

    def test_reject_missing_extra_empty_or_changed_asset(self):
        release.assemble(self.raw, self.dist, VERSION)
        file = self.dist / "Orbit-Companion-Setup.exe"
        original = file.read_bytes()
        for data in (None, b"", b"changed"):
            file.unlink(missing_ok=True)
            if data is not None:
                file.write_bytes(data)
            with self.assertRaises(ValueError):
                release.check(self.dist, VERSION)
        file.write_bytes(original)
        (self.dist / "unexpected").touch()
        with self.assertRaises(ValueError):
            release.check(self.dist, VERSION)

    def test_do_not_rehash_corruption_after_download(self):
        file = self.raw / "release-windows" / "Orbit-Companion-Setup.exe"
        file.write_bytes(b"corrupt")
        with self.assertRaises(ValueError):
            release.assemble(self.raw, self.dist, VERSION)

    def test_duplicate_or_missing_checksums_are_rejected(self):
        release.assemble(self.raw, self.dist, VERSION)
        sums = self.dist / "SHA256SUMS"
        lines = sums.read_text().splitlines(keepends=True)
        for bad in (lines[:-1], lines + lines[:1]):
            sums.write_text("".join(bad))
            with self.assertRaises(ValueError):
                release.check(self.dist, VERSION)

    def test_linux_payload_metadata_and_sidecar_on_both_architectures(self):
        for group, arch in release.GROUPS.items():
            if not arch:
                continue
            with self.subTest(arch=arch):
                folder = self.raw / group
                binary = self.root / "orbit"
                binary.write_bytes(b"synthetic linux executable")
                with tarfile.open(next(folder.glob("*.tar.gz")), "w:gz") as archive:
                    archive.add(binary, arcname=f"orbit-rs-{VERSION}-{arch}/usr/bin/orbit-rs")
                image = next(folder.glob("*.AppImage"))
                sidecar = next(folder.glob("*.zsync"))
                sidecar.write_text(f"Filename: {image.name}\nLength: {image.stat().st_size}\n\n")
                debarch = {"x86_64": "amd64", "aarch64": "arm64"}[arch]

                def query(args, **kwargs):
                    if args[0] == "rpm":
                        return f"orbit-rs {VERSION}-1 {arch}"
                    return {"Package": "orbit-rs", "Version": VERSION, "Architecture": debarch}[args[-1]]

                def extract(args, cwd, **kwargs):
                    self.assertEqual(args, [image.resolve(), "--appimage-extract"])
                    root = Path(cwd) / "squashfs-root"
                    (root / "usr/bin").mkdir(parents=True)
                    (root / "usr/bin/orbit-rs").write_bytes(binary.read_bytes())
                    (root / "orbit-rs.desktop").write_text(
                        f"X-AppImage-Version={VERSION}\nX-AppImage-Arch={arch}\n")

                with patch.object(release.subprocess, "check_output", side_effect=query) as metadata, \
                        patch.object(release.subprocess, "run", side_effect=extract):
                    release.linux(folder, VERSION, binary, arch)
                    sidecar.write_bytes(b"Filename: wrong\n")
                    with self.assertRaisesRegex(ValueError, "zsync"):
                        release.linux(folder, VERSION, binary, arch)
                    metadata.side_effect = lambda *args, **kwargs: "wrong"
                    with self.assertRaisesRegex(ValueError, "Debian"):
                        release.linux(folder, VERSION, binary, arch)

    def test_portable_and_installer_must_match_the_build(self):
        folder = self.raw / "release-windows"
        binary = self.root / "orbit.exe"
        binary.write_bytes(b"current payload")
        setup = folder / "Orbit-Companion-Setup.exe"
        setup.write_bytes(b"installer current payload")
        for payload, marker in [(b"stale", True), (binary.read_bytes(), False), (binary.read_bytes(), True)]:
            with zipfile.ZipFile(next(folder.glob("*.zip")), "w") as archive:
                archive.writestr("Orbit Companion/orbit.exe", payload)
                if marker:
                    archive.writestr("Orbit Companion/portable.txt", "portable")
            if marker and payload == binary.read_bytes():
                release.windows(folder, VERSION, binary)
            else:
                with self.assertRaises(ValueError):
                    release.windows(folder, VERSION, binary)
        setup.write_bytes(b"wrong")
        with self.assertRaises(ValueError):
            release.windows(folder, VERSION, binary)
