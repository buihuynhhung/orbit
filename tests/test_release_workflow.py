"""Exercise the actual release graph without invoking a publisher or using GitHub credentials."""
from pathlib import Path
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


class WorkflowTests(unittest.TestCase):
    def test_push_and_auto_rehearsal_use_the_same_selector(self):
        step = next(s for s in JOBS["version"]["steps"] if s.get("id") == "next")
        self.assertEqual(step["env"]["BUMP"], "${{ inputs.bump || 'auto' }}")
        self.assertIn('scripts/set_version.py --next "$BUMP" $(git tag)', step["run"])
        bump = FLOW["on"]["workflow_dispatch"]["inputs"]["bump"]
        self.assertIn("auto", bump["options"])
        self.assertEqual(bump["default"], "patch")

    def test_multi_model_agent_release_once_then_patch_from_highest_version(self):
        cases = [
            ((1, 7, 0), ["v1.7.0"], "1.8.0"),
            ((1, 7, 3), [], "1.8.0"),
            ((1, 6, 0), ["v1.7.1"], "1.8.0"),
            ((1, 7, 0), ["v1.8.0"], "1.8.1"),
            ((1, 8, 2), [], "1.8.3"),
            ((1, 7, 0), ["fork-v2.0.3"], "2.0.4"),
        ]
        for current, tags, expected in cases:
            with self.subTest(current=current, tags=tags), patch.object(set_version, "current", return_value=current):
                self.assertEqual(set_version.next_version("auto", tags), expected)

    def test_versions_below_1_8_floor_jump_once_to_1_8_0(self):
        cases = [
            ((1, 0, 24), ["v1.0.25", "unrelated"], "1.8.0"),
            ((1, 5, 1), ["v1.5.1"], "1.8.0"),
            ((1, 6, 0), ["v1.6.0"], "1.8.0"),
            ((1, 6, 1), ["v1.6.1"], "1.8.0"),
            ((1, 6, 5), [], "1.8.0"),
            ((1, 6, 0), ["v1.7.0"], "1.8.0"),
            ((1, 7, 0), ["v1.6.1"], "1.8.0"),
            ((1, 7, 2), ["v1.6.8"], "1.8.0"),
            ((1, 6, 0), ["fork-v2.0.3"], "2.0.4"),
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
        for op in ("git tag ", "git push ", "gh release create"):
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
                         "github.ref == 'refs/heads/main' && (github.event_name == 'push' || !inputs.dry_run)")
        self.assertEqual(FLOW["permissions"], {"contents": "read"})
        for name, job in JOBS.items():
            if name != "publish":
                self.assertNotIn("write", job.get("permissions", {}).values())
                self.assertFalse(any("git push" in c or "gh release" in c for c in commands(name)))
