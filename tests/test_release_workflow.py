"""Exercise the actual release graph without invoking a publisher or using GitHub credentials."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import yaml
from scripts import set_version


ROOT = Path(__file__).resolve().parents[1]
FLOW = yaml.load((ROOT / ".github/workflows/release.yml").read_text("utf-8"), Loader=yaml.BaseLoader)
JOBS = FLOW["jobs"]
GATES = ("cargo fmt --all -- --check", "cargo clippy --workspace --all-targets --locked -- -D warnings",
         "cargo test --workspace --locked")


def commands(job):
    return [step.get("run", "").strip() for step in JOBS[job]["steps"]]


def reaches_publish(failing_os, failing_command):
    # Simulate GitHub's implicit success() on needs. Reject overrides rather than
    # assuming arbitrary Actions expressions have the same behavior.
    def succeeds(name):
        job = JOBS[name]
        needs = job.get("needs", [])
        if isinstance(needs, str):
            needs = [needs]
        if job.get("continue-on-error") or ("if" in job and name != "publish"):
            raise AssertionError(f"unsupported gate override in {name}")
        if not all(succeeds(parent) for parent in needs):
            return False
        for step in job["steps"]:
            if name == failing_os and step.get("run", "").strip() == failing_command:
                return bool(step.get("continue-on-error") or step.get("if"))
        return True
    return succeeds("publish")


BASH = shutil.which("bash", path=r"C:\Program Files\Git\bin" if os.name == "nt" else None)


class WorkflowTests(unittest.TestCase):
    def test_push_and_pull_request_never_start_release(self):
        self.assertEqual(list(FLOW["on"]), ["workflow_dispatch"])
        inputs = FLOW["on"]["workflow_dispatch"]["inputs"]
        self.assertEqual(inputs["bump"]["default"], "select")
        self.assertEqual(inputs["bump"]["options"], ["select", "major"])
        self.assertEqual(inputs["dry_run"]["type"], "boolean")

    def test_release_candidate_cli(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "scripts").mkdir()
        shutil.copy(ROOT / "scripts/set_version.py", root / "scripts")
        app = root / "src/crates/orbit-app/Cargo.toml"
        app.parent.mkdir(parents=True)
        app.write_text('version = "1.9.6"')
        base = "60a86f1f5e3a0e73afa9494e371c79acfcf63505"
        # CLI consumes the remote tag inventory on stdin, never a real Git remote.
        for bump, tags, ok in [
            ("major", [base + " refs/tags/v1.9.6"], True),
            ("major", [], False),
            ("major", ["bad refs/tags/v1.9.6"], False),
            ("major", [base + " refs/tags/v1.9.6", base + " refs/tags/v1.9.7"], False),
            ("major", [base + " refs/tags/v1.9.6", base + " refs/tags/v2.0.0"], False),
            ("auto", [base + " refs/tags/v1.9.6"], False),
            ("select", [base + " refs/tags/v1.9.6"], False),
            ("patch", [base + " refs/tags/v1.9.6"], False),
        ]:
            with self.subTest(bump=bump, tags=tags):
                result = subprocess.run([sys.executable, "-B", "scripts/set_version.py", "--candidate", bump],
                                        cwd=root, input="\n".join(tags), text=True, capture_output=True)
                self.assertEqual(result.returncode == 0, ok, result.stderr)
                self.assertEqual(result.stdout.strip(), "2.0.0" if ok else "")

    @unittest.skipUnless(BASH, "Bash required for the Ubuntu release gate")
    def test_publish_preflight_offline(self):
        preflight = next(cmd for cmd in commands("publish") if "gh api --paginate" in cmd)
        mocks = r"""
        git() {
          case "$1 $2" in
            "rev-parse HEAD") echo "$HEAD_SHA" ;;
            "ls-remote --exit-code") echo "$MAIN_SHA" ;;
            "ls-remote --refs") echo "60a86f1f5e3a0e73afa9494e371c79acfcf63505 refs/tags/v1.9.6" ;;
            "merge-base --is-ancestor") test "$ANCESTOR" = yes ;;
            *) return 99 ;;
          esac
        }
        gh() { echo "$DUPLICATE"; return "$API_STATUS"; }
        python3() { read -r line && test "$2" = --candidate && test "$3" = major && echo 2.0.0; }
        """
        sha = "a" * 40

        env = dict(PATH=os.environ["PATH"], GITHUB_REF="refs/heads/main", GITHUB_SHA=sha,
                   EXPECTED_SHA=sha, HEAD_SHA=sha, MAIN_SHA=sha, ANCESTOR="yes",
                   BUMP="major", VERSION="2.0.0", DUPLICATE="", API_STATUS="0")
        for change in ({}, {"GITHUB_REF": "refs/heads/topic"}, {"MAIN_SHA": "moved"},
                       {"HEAD_SHA": "wrong"}, {"EXPECTED_SHA": ""}, {"ANCESTOR": "no"},
                       {"VERSION": "1.9.7"}, {"DUPLICATE": "v2.0.0"}, {"API_STATUS": "1"}):
            with self.subTest(change=change):
                result = subprocess.run([BASH, "-c", mocks + preflight], env=env | change,
                                        cwd=ROOT, capture_output=True, text=True)
                self.assertEqual(result.returncode == 0, not change, result.stderr)

    def test_mcp_integration_release_once_then_patch_from_highest_version(self):
        cases = [
            ((1, 8, 0), ["v1.8.0"], "1.9.0"),
            ((1, 8, 3), [], "1.9.0"),
            ((1, 7, 0), ["v1.8.1"], "1.9.0"),
            ((1, 8, 0), ["v1.9.0"], "1.9.1"),
            ((1, 9, 2), [], "1.9.3"),
            ((1, 8, 0), ["fork-v2.0.3"], "2.0.4"),
        ]
        for current, tags, expected in cases:
            with self.subTest(current=current, tags=tags), patch.object(set_version, "current", return_value=current):
                self.assertEqual(set_version.next_version("auto", tags), expected)

    def test_versions_below_1_9_floor_jump_once_to_1_9_0(self):
        cases = [
            ((1, 0, 24), ["v1.0.25", "unrelated"], "1.9.0"),
            ((1, 5, 1), ["v1.5.1"], "1.9.0"),
            ((1, 6, 0), ["v1.6.0"], "1.9.0"),
            ((1, 7, 0), ["v1.7.0"], "1.9.0"),
            ((1, 7, 2), ["v1.6.8"], "1.9.0"),
            ((1, 8, 0), ["v1.8.0"], "1.9.0"),
            ((1, 8, 5), [], "1.9.0"),
            ((1, 8, 0), ["fork-v2.0.3"], "2.0.4"),
        ]
        for current, tags, expected in cases:
            with self.subTest(current=current, tags=tags), patch.object(set_version, "current", return_value=current):
                self.assertEqual(set_version.next_version("auto", tags), expected)

    def test_manual_bumps_stay_explicit(self):
        with patch.object(set_version, "current", return_value=(1, 0, 24)):
            self.assertEqual(set_version.next_version("patch", []), "1.0.25")
            self.assertEqual(set_version.next_version("minor", ["v1.1.0"]), "1.2.0")
            self.assertEqual(set_version.next_version("major", []), "2.0.0")

    def test_each_os_failure_blocks_publish(self):
        self.assertTrue(reaches_publish(None, None))
        for os in ("windows", "linux"):
            for command in GATES:
                with self.subTest(os=os, command=command):
                    self.assertFalse(reaches_publish(os, command))

    def test_checks_use_versioned_source_before_packaging(self):
        for os in ("windows", "linux"):
            runs = commands(os)
            version = next(i for i, cmd in enumerate(runs) if "scripts/set_version.py" in cmd)
            build = next(i for i, cmd in enumerate(runs) if "cargo build" in cmd)
            for command in GATES:
                self.assertIn(command, runs[version+1:build])
                self.assertEqual(JOBS[os]["steps"][runs.index(command)]["working-directory"], "src")
            self.assertTrue(any("verify_release.py stage" in cmd for cmd in runs[build:]))
            checkout = JOBS[os]["steps"][0]
            self.assertTrue(checkout["uses"].startswith("actions/checkout@"))
            self.assertNotIn("ref", checkout.get("with", {}))

    def test_verification_precedes_tag_and_publish(self):
        self.assertIn("verify", JOBS["publish"]["needs"])
        for os in ("windows", "linux"):
            self.assertIn(os, JOBS["verify"]["needs"])
        self.assertTrue(any("verify_release.py assemble" in c for c in commands("verify")))
        runs = commands("publish")
        check = next(i for i, cmd in enumerate(runs) if "verify_release.py check" in cmd)
        for op in ("git commit ", "git push --atomic ", "gh release create"):
            self.assertLess(check, next(i for i, cmd in enumerate(runs) if op in cmd))

    def test_cannot_skip_the_verified_download(self):
        self.assertEqual(JOBS["linux"]["strategy"]["matrix"]["runner"],
                         ["ubuntu-22.04", "ubuntu-22.04-arm"])
        for name in ("verify", "publish"):
            for step in JOBS[name]["steps"]:
                self.assertNotIn("continue-on-error", step)
                self.assertNotIn("if", step)
        check = next(cmd for cmd in commands("publish") if "verify_release.py check" in cmd)
        self.assertIn("sha256sum --check --strict", check)
        self.assertIn("GITHUB_STEP_SUMMARY", "\n".join(commands("verify")))
        self.assertTrue(any(step.get("with", {}).get("name") == "verified-release"
                            for step in JOBS["publish"]["steps"]))

    def test_dry_run_cannot_write(self):
        self.assertEqual(FLOW["on"]["workflow_dispatch"]["inputs"]["dry_run"]["default"], "true")
        self.assertEqual(JOBS["publish"]["if"],
                         "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && "
                         "toJSON(inputs.dry_run) == 'false' && inputs.bump == 'major' && inputs.expected_sha == github.sha")
        self.assertEqual(FLOW["permissions"], {"contents": "read"})
        self.assertEqual(JOBS["publish"]["permissions"], {"contents": "write"})
        for name, job in JOBS.items():
            if name != "publish":
                self.assertNotIn("write", job.get("permissions", {}).values())
                for cmd in commands(name):
                    self.assertNotRegex(cmd, r"git (commit|push|tag) |gh release create")

    def test_publish_rechecks_before_commit_and_guards_both_refs(self):
        for job in ("version", "publish"):
            script = "\n".join(commands(job))
            self.assertIn('scripts/set_version.py --candidate "$BUMP"', script)
            self.assertIn("git ls-remote --refs --tags origin", script)
        for gate in ("gh api --paginate", 'git ls-remote --exit-code origin refs/heads/main',
                     'git rev-parse HEAD', '--candidate', 'git merge-base --is-ancestor'):
            self.assertLess(script.index(gate), script.index("git commit "))
        self.assertIn('--force-with-lease="refs/heads/main:$GITHUB_SHA"', script)
        self.assertIn('--force-with-lease="refs/tags/$tag:"', script)
        self.assertNotIn("git checkout -B", script)
