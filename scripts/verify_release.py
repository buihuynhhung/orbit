"""Verify each native build, then compare downloaded assets with the builder checksums."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

GROUPS = {"release-windows": None, "release-ubuntu-22.04": "x86_64",
          "release-ubuntu-22.04-arm": "aarch64"}
SUMS = "SHA256SUMS"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def names(group, version):
    arch = GROUPS[group]
    if arch is None:
        return {"Orbit-Companion-Setup.exe", f"Orbit-Companion-Portable-{version}.zip"}
    deb = {"x86_64": "amd64", "aarch64": "arm64"}[arch]
    image = f"Orbit-Companion-{version}-{arch}.AppImage"
    return {f"orbit-rs_{version}_{deb}.deb", f"orbit-rs-{version}-1.{arch}.rpm",
            f"orbit-rs-{version}-{arch}.tar.gz", image, image + ".zsync"}


def inventory(folder, expected):
    actual = {p.name for p in folder.iterdir()}
    require(actual == expected, f"{folder}: missing {expected-actual}, extra {actual-expected}")
    for p in folder.iterdir():
        require(not p.is_symlink() and p.is_file() and p.stat().st_size, f"Invalid asset {p}")


def checksum_text(folder, assets):
    lines = []
    for name in sorted(assets):
        digest = hashlib.sha256((folder / name).read_bytes()).hexdigest()
        lines.append(f"{digest}  {name}\n")
    return "".join(lines)


def manifest(folder, assets):
    (folder / SUMS).write_bytes(checksum_text(folder, assets).encode("ascii"))


def verify(folder, assets):
    inventory(folder, assets | {SUMS})
    require((folder / SUMS).read_text("ascii") == checksum_text(folder, assets),
            f"Checksum or inventory mismatch in {folder}")


def windows(folder, version, binary):
    app = binary.read_bytes()
    require(app and app in (folder / "Orbit-Companion-Setup.exe").read_bytes(),
            "Installer does not embed the release executable")
    with zipfile.ZipFile(folder / f"Orbit-Companion-Portable-{version}.zip") as archive:
        exe, marker = "Orbit Companion/orbit.exe", "Orbit Companion/portable.txt"
        require(sorted(archive.namelist()) == sorted([exe, marker]), "Unexpected portable ZIP contents")
        require(archive.read(exe) == app and archive.read(marker).strip(), "Invalid portable payload")


def linux(folder, version, binary, arch):
    deb = next(folder.glob("*.deb"))
    rpm = next(folder.glob("*.rpm"))
    debarch = {"x86_64": "amd64", "aarch64": "arm64"}[arch]
    for key, expected in (("Package", "orbit-rs"), ("Version", version), ("Architecture", debarch)):
        actual = subprocess.check_output(["dpkg-deb", "-f", deb, key], text=True).strip()
        require(actual == expected, f"Wrong Debian {key}")
    metadata = subprocess.check_output(
        ["rpm", "-qp", "--qf", "%{NAME} %{VERSION}-%{RELEASE} %{ARCH}", rpm], text=True)
    require(metadata == f"orbit-rs {version}-1 {arch}", "Wrong RPM metadata")
    app = binary.read_bytes()
    with tarfile.open(next(folder.glob("*.tar.gz")), "r:gz") as archive:
        member = archive.getmember(f"orbit-rs-{version}-{arch}/usr/bin/orbit-rs")
        require(member.isfile() and archive.extractfile(member).read() == app, "Wrong tar payload")
    image = next(folder.glob("*.AppImage")).resolve()
    # Run only the pinned AppImage runtime's extraction mode on its native builder.
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run([image, "--appimage-extract"], cwd=tmp, check=True, stdout=subprocess.DEVNULL)
        root = Path(tmp) / "squashfs-root"
        desktop = (root / "orbit-rs.desktop").read_text("utf-8").splitlines()
        require(f"X-AppImage-Version={version}" in desktop and f"X-AppImage-Arch={arch}" in desktop
                and (root / "usr/bin/orbit-rs").read_bytes() == app, "Wrong AppImage payload")
    headers = next(folder.glob("*.zsync")).read_bytes().split(b"\n\n", 1)[0].splitlines()
    require(f"Filename: {image.name}".encode() in headers and
            f"Length: {image.stat().st_size}".encode() in headers, "Wrong zsync target")


def stage(folder, version, group, binary):
    assets = names(group, version)
    inventory(folder, assets)
    if GROUPS[group] is None:
        windows(folder, version, binary)
    else:
        linux(folder, version, binary, GROUPS[group])
    manifest(folder, assets)


def check(folder, version):
    verify(folder, set().union(*(names(group, version) for group in GROUPS)))


def assemble(raw, dist, version):
    require({p.name for p in raw.iterdir()} == set(GROUPS), "Missing or extra builder")
    for group in GROUPS:
        verify(raw / group, names(group, version))
    dist.mkdir()
    for group in GROUPS:
        for name in names(group, version):
            shutil.copyfile(raw / group / name, dist / name)
    # Keep the original hashes. Never bless a changed download by hashing it again.
    lines = [line for group in GROUPS for line in (raw / group / SUMS).read_text("ascii").splitlines(True)]
    (dist / SUMS).write_bytes("".join(sorted(lines, key=lambda line: line.split("  ", 1)[1])).encode("ascii"))
    check(dist, version)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("stage", "assemble", "check"))
    parser.add_argument("version")
    parser.add_argument("folder", type=Path)
    parser.add_argument("--group", choices=GROUPS)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--dist", type=Path)
    args = parser.parse_args()
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", args.version), "Invalid release version")
    if args.mode == "stage":
        require(args.group and args.binary, "stage requires --group and --binary")
        stage(args.folder, args.version, args.group, args.binary)
    elif args.mode == "assemble":
        require(args.dist, "assemble requires --dist")
        assemble(args.folder, args.dist, args.version)
    else:
        check(args.folder, args.version)
