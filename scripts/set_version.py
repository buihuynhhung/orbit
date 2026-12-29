"""Sets Orbit's version everywhere it is written, or prints the next one.

    python scripts/set_version.py 1.0.13     writes 1.0.13 into orbit-app, orbit-setup, Cargo.lock and CLAUDE.md
    python scripts/set_version.py --next auto [tag ...]
                                              previews the legacy automatic policy (local only)
    python scripts/set_version.py --next patch [tag ...]
                                              prints the version after the highest of Cargo.toml and the given tags
                                              (tags may be 1.0.12, v1.0.12 or fork-v1.0.12; others are ignored)

    git ls-remote --refs --tags origin | python scripts/set_version.py --candidate major
                                              validates the reviewed 2.0.0 transition before packaging or publishing.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOMLS = [ROOT / "src/crates/orbit-app/Cargo.toml", ROOT / "src/crates/orbit-setup/Cargo.toml"]
LOCK = ROOT / "src/Cargo.lock"
CLAUDE = ROOT / "CLAUDE.md"
SEMVER = re.compile(r"^(?:fork-)?v?(\d+)\.(\d+)\.(\d+)$")


def current() -> tuple[int, int, int]:
    text = TOMLS[0].read_text("utf-8")
    return tuple(int(p) for p in re.search(r'^version = "(\d+)\.(\d+)\.(\d+)"', text, re.M).groups())


def highest(tags: list[str]) -> tuple[int, int, int]:
    seen = [current()] + [tuple(int(p) for p in m.groups()) for t in tags if (m := SEMVER.match(t.strip()))]
    return max(seen)


def next_version(bump: str, tags: list[str]) -> str:
    major, minor, patch = highest(tags)
    # MCP Integration starts the 1.9 line. A tag alone retires this floor
    # even if the release commit has not reached main yet.
    if bump == "auto" and (major, minor, patch) < (1, 9, 0):
        return "1.9.0"
    if bump == "major":
        return f"{major + 1}.0.0"
    if bump == "minor":
        return f"{major}.{minor + 1}.0"
    return f"{major}.{minor}.{patch + 1}"


def candidate(bump: str, refs: str) -> str:
    # Pin this release window. A later release requires reviewing the baseline again.
    tags = {}
    for line in refs.splitlines():
        sha, ref = line.split()
        tags[ref.removeprefix("refs/tags/")] = sha
    if bump != "major" or current() != (1, 9, 6):
        sys.exit("Select major from app version 1.9.6")
    if tags.get("v1.9.6") != "60a86f1f5e3a0e73afa9494e371c79acfcf63505":
        sys.exit("Missing or changed v1.9.6")
    if highest(list(tags)) != (1, 9, 6):
        sys.exit("A newer version already exists")
    return next_version(bump, list(tags))


def write(version: str) -> None:
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        sys.exit(f"not a version: {version}")
    for toml in TOMLS:
        text = toml.read_text("utf-8")
        toml.write_text(re.sub(r'^version = "[^"]+"', f'version = "{version}"', text, count=1, flags=re.M), "utf-8")
    lock = LOCK.read_text("utf-8")
    for name in ("orbit-app", "orbit-setup"):
        lock = re.sub(rf'(name = "{name}"\nversion = )"[^"]+"', rf'\g<1>"{version}"', lock)
    LOCK.write_text(lock, "utf-8")
    claude = CLAUDE.read_text("utf-8")
    CLAUDE.write_text(re.sub(r"The app has shipped \([^)]+\)", f"The app has shipped ({version})", claude), "utf-8")
    print(version)


if __name__ == "__main__":
    args = sys.argv[1:]
    if args[:1] == ["--candidate"] and len(args) == 2:
        print(candidate(args[1], sys.stdin.read()))
    elif args[:1] == ["--next"] and len(args) >= 2 and args[1] in ("auto", "major", "minor", "patch"):
        print(next_version(args[1], args[2:]))
    elif len(args) == 1:
        write(args[0])
    else:
        sys.exit(__doc__)
