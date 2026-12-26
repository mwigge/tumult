#!/usr/bin/env python3
"""Tests of run-examples-proof.sh, with stand-ins for tumult, docker and sudo.

The script runs in a copy of the files it reads. The stand-ins write each
call to a log, with the home folder and the policy file the call had.
"""

import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PAGE = "docs/plugins/tumult-ssh.md"
READ = [
    "scripts/run-examples-proof.sh",
    "scripts/check-proof-journals.py",
    "labs/kit/labkit/journal_reader.py",
    "examples/expectations.json",
    "examples/ssh-remote.toon",
    "plugins/tumult-pumba/actions/stress-container.sh",
    "gamedays/q2-postgres-resilience.gameday.toon",
    PAGE,
]
# Writes its arguments, its home and the entries of its policy file.
TUMULT = """#!/bin/sh
policy=none
[ ! -f "$HOME/.tumult/tools.toon" ] || policy=$(tr '\\n' ' ' < "$HOME/.tumult/tools.toon")
echo "tumult|$*|$(basename "$HOME")|${TUMULT_STRESS_IMAGE:-default}|$policy" >> "$LOG"
[ "$1 $2" != "tools allow-step" ] || echo "allowed $4" >> "$HOME/.tumult/tools.toon"
case "$*" in *redis-chaos*) exit 3 ;; esac
"""
DOCKER = """#!/bin/sh
echo "docker|$*" >> "$LOG"
exit "$DOCKER_EXIT"
"""
SUDO = """#!/bin/sh
echo "sudo|$*" >> "$LOG"
[ "$1" != "-E" ] || shift
exec "$@"
"""


class ProofRun(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        for name in READ:
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, self.root / name)
        bin_dir = self.root / "bin"
        bin_dir.mkdir()
        for name, text in [("tumult", TUMULT), ("docker", DOCKER), ("sudo", SUDO)]:
            (bin_dir / name).write_text(text)
            (bin_dir / name).chmod(0o755)
        (self.root / "work").mkdir()
        (self.root / "user-home").mkdir()

    def run_proof(self, docker_exit=0):
        done = subprocess.run(
            ["bash", "scripts/run-examples-proof.sh", str(self.root / "work")],
            cwd=self.root,
            env={
                "PATH": f"{self.root / 'bin'}:{os.environ['PATH']}",
                "HOME": str(self.root / "user-home"),
                "TUMULT": str(self.root / "bin/tumult"),
                "LOG": str(self.root / "log"),
                "DOCKER_EXIT": str(docker_exit),
            },
            capture_output=True,
            text=True,
        )
        log = self.root / "log"
        lines = log.read_text().splitlines() if log.exists() else []
        return done, [line.split("|") for line in lines]

    def runs(self, calls):
        """The home, the stress image and the policy of each run, by file."""
        found = {}
        for call in calls:
            if call[0] != "tumult":
                continue
            words = call[1].split()
            if words[0] == "run":
                found[Path(words[1]).stem] = call[2:]
            elif words[:2] == ["gameday", "run"]:
                found["gameday"] = call[2:]
        return found

    def test_a_file_runs_with_no_policy_file_and_only_ssh_remote_gets_one(self):
        done, calls = self.run_proof()
        self.assertEqual(done.returncode, 0, done.stderr)
        runs = self.runs(calls)
        self.assertGreater(len(runs), 10)
        allowed = "allowed ssh-check allowed ssh-uname allowed ssh-cpu-stress "
        for name, (home, image, policy) in runs.items():
            wanted = ("ssh-home", allowed) if name == "ssh-remote" else None
            self.assertEqual(
                (home, policy), wanted or ("user-home", "none"), f"{name} {image}"
            )
            self.assertEqual(image, "default", name)

    def test_the_page_names_one_command_for_each_step_of_ssh_remote(self):
        steps = re.findall(
            r"- name: (\S+)", (ROOT / "examples/ssh-remote.toon").read_text()
        )
        commands = re.findall(
            r"^tumult tools allow-step examples/ssh-remote\.toon (\S+)$",
            (ROOT / PAGE).read_text(),
            re.M,
        )
        self.assertEqual(commands, steps)

    def test_a_page_with_no_command_stops_the_proof(self):
        page = self.root / PAGE
        page.write_text(page.read_text().replace("tumult tools allow-step", "x"))
        done, _ = self.run_proof()
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("names no allow-step command", done.stderr)

    def test_a_machine_that_can_not_run_the_stress_image_uses_the_one_of_the_lab(self):
        done, calls = self.run_proof(docker_exit=132)
        self.assertEqual(done.returncode, 0, done.stderr)
        runs = self.runs(calls)
        entry = 'images[1]: "tumult-sshd:lab" '
        for name in ("api-saturation", "gameday"):
            self.assertEqual(
                runs[name], ["stress-home", "tumult-sshd:lab", entry], name
            )
        self.assertEqual(runs["mysql-chaos"], ["user-home", "default", "none"])

    def test_the_check_of_the_stress_image_starts_the_default_of_the_plugin(self):
        _, calls = self.run_proof()
        started = [call[1] for call in calls if call[0] == "docker"]
        self.assertEqual(len(started), 1)
        self.assertRegex(started[0], r"ghcr\.io/\S+/stress-ng:\S+@sha256:[0-9a-f]{64} ")

    def test_the_two_files_that_change_the_machine_run_as_root(self):
        _, calls = self.run_proof()
        as_root = [call[1] for call in calls if call[0] == "sudo"]
        files = [re.search(r"examples/(\S+)\.toon", line).group(1) for line in as_root]
        self.assertEqual(sorted(files), ["dns-redirect-chaos", "network-latency"])

    def test_a_failed_run_does_not_stop_the_rest_and_leaves_no_old_journal(self):
        old = self.root / "examples/recorded/redis-chaos.journal.toon"
        old.parent.mkdir()
        old.write_text("old")
        done, calls = self.run_proof()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("redis-chaos ended with exit code 3", done.stdout)
        self.assertFalse(old.exists())
        self.assertIn("gameday", self.runs(calls))


if __name__ == "__main__":
    unittest.main()
