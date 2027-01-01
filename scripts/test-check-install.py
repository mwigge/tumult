#!/usr/bin/env python3
"""Tests of scripts/check-install.py. They need no Docker and no network: a
stand-in for docker runs the steps of a container here, on archives that hold
small shell scripts in the place of the programs."""

import contextlib
import importlib.util
import io
import os
import re
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location(
    "check_install", Path(__file__).with_name("check-install.py")
)
install = importlib.util.module_from_spec(spec)
spec.loader.exec_module(install)

# It logs each call to STUB_LOG. A pull of the image that STUB_NO_PULL names
# fails STUB_PULL_FAILS times. A run does the steps in a folder of its own.
DOCKER = r"""
import os, subprocess, sys, tempfile

args, log = sys.argv[1:], os.environ["STUB_LOG"]
with open(log, "a") as out:
    out.write(" ".join(args[:-1] if args[0] == "run" else args) + "\n")
if args[0] == "pull":
    asked = sum(line.strip() == " ".join(args) for line in open(log))
    slow = args[-1].startswith(os.environ.get("STUB_NO_PULL", "none"))
    if slow and asked <= int(os.environ.get("STUB_PULL_FAILS", "0")):
        sys.exit("net/http: TLS handshake timeout")
    sys.exit(0)
archives = next(a for a in args if a.endswith(":/archives:ro")).split(":")[0]
image, script = args[-4], args[-1].replace("/archives", archives)
if os.environ.get("STUB_NO_START"):
    print("docker: Error response from daemon: no space left", file=sys.stderr)
    sys.exit(125)
settings = [args[i + 1] for i, a in enumerate(args) if a == "--env"]
with tempfile.TemporaryDirectory() as home:
    env = {"PATH": os.environ["PATH"], "HOME": home, "IMAGE": image}
    env.update(setting.split("=", 1) for setting in settings)
    sys.exit(subprocess.run(["sh", "-c", script], env=env).returncode)
"""
# What the stand-in of a program does: it says its version, and tumult also
# makes and runs an experiment.
PROGRAM = """#!/bin/sh
{fault}
case "$1" in
    --version) echo "{name} 9.9.9" ;;
    init) echo made > experiment.toon ;;
    run) test -s "$2" && echo "the run is completed" ;;
esac
"""
LOADER = "error while loading shared libraries: libstdc++.so.6: cannot open"
EVERY = ["Arch", "Debian", "Fedora", "Rocky", "Alpine"]


def write_archives(folder, target, faults):
    """The two archives of v9.9.9 for `target`. `faults` gives a program more
    shell lines at its start."""
    for archive in ("tumult", "tumultd"):
        name = f"{archive}-v9.9.9-{target}"
        with tarfile.open(folder / f"{name}.tar.gz", "w:gz") as out:
            for program in (archive, "tumult-net-proxyd"):
                text = PROGRAM.format(name=program, fault=faults.get(program, ""))
                member = tarfile.TarInfo(f"{name}/{program}")
                member.size, member.mode = len(text), 0o755
                out.addfile(member, io.BytesIO(text.encode()))


class CheckTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.archives = self.folder / "archives"
        self.archives.mkdir()
        (self.folder / "bin").mkdir()
        docker = self.folder / "bin/docker"
        docker.write_text(f"#!{sys.executable}\n{DOCKER}")
        docker.chmod(0o755)
        self.log = self.folder / "calls"
        self.log.touch()

    def check(self, *only, faults=None, machine="x86_64", env=None, archives=True):
        """Run the check; give its exit code and all it printed."""
        if archives:
            for target in set(install.BUILDS[machine]):
                write_archives(self.archives, target, faults or {})
        path = f"{self.folder / 'bin'}:{os.environ['PATH']}"
        env = {"PATH": path, "STUB_LOG": str(self.log), **(env or {})}
        said = io.StringIO()
        with (
            mock.patch.dict(os.environ, env),
            mock.patch.object(install.platform, "machine", return_value=machine),
            mock.patch.object(install.time, "sleep") as self.sleep,
            contextlib.redirect_stdout(said),
            contextlib.redirect_stderr(said),
        ):
            code = install.main(["check", "9.9.9", str(self.archives), *only])
        return code, said.getvalue()

    def calls(self, kind):
        lines = self.log.read_text().splitlines()
        return [line for line in lines if line.startswith(kind)]

    def test_programs_that_start_everywhere_pass_on_all_five(self):
        code, said = self.check()
        self.assertEqual(code, 0, said)
        for name in EVERY:
            self.assertIn(f"✓ {name}, musl", said)
        self.assertEqual(len(self.calls("pull")), 5)
        # The gnu build on the four with glibc, the musl build on all five.
        self.assertEqual(len(self.calls("run")), 9)
        self.assertIn("✓ Rocky, gnu", said)
        self.assertNotIn("Alpine, gnu", said)
        self.assertIn("the run is completed", said)

    def test_a_container_is_clean_and_has_no_network(self):
        self.check()
        for call in self.calls("run"):
            self.assertIn("run --rm --network none --pull never ", call)

    def test_arm_runs_the_musl_build_where_the_image_has_one_for_arm(self):
        code, said = self.check(machine="aarch64")
        self.assertEqual(code, 0, said)
        self.assertEqual(len(self.calls("run")), 4)
        self.assertIn("Arch: not checked", said)
        self.assertNotIn("gnu", said)

    def test_a_broken_program_names_its_distribution_and_its_step(self):
        fault = 'case "$IMAGE" in fedora:*) echo Illegal instruction; exit 132 ;; esac'
        code, said = self.check(faults={"tumultd": fault})
        self.assertEqual(code, 1)
        self.assertIn(
            "✗ Fedora, musl: failed at: tumultd --version\n  Illegal instruction",
            said,
        )
        # The other distributions are checked all the same.
        self.assertIn("✓ Alpine, musl", said)
        self.assertEqual(said.count("✗"), 2, said)
        # A program that fails is not tried again.
        self.assertEqual(len(self.calls("run")), 9)

    def test_a_missing_library_is_told_in_the_words_of_the_loader(self):
        fault = f'case "$IMAGE" in debian:*) echo "{LOADER}" >&2; exit 127 ;; esac'
        code, said = self.check(faults={"tumult-net-proxyd": fault})
        self.assertEqual(code, 1)
        self.assertIn(
            f"✗ Debian, gnu: failed at: tumult-net-proxyd --version\n  {LOADER}", said
        )

    def test_a_first_experiment_that_fails_stops_the_release(self):
        fault = '[ "$1" != run ] || { echo "the run failed"; exit 1; }'
        code, said = self.check("Alpine", faults={"tumult": fault})
        self.assertEqual(code, 1)
        self.assertIn(
            "✗ Alpine, musl: failed at: tumult run experiment.toon\n  the run failed",
            said,
        )

    def test_a_program_of_another_version_is_a_fault(self):
        code, said = self.check(
            "Alpine", faults={"tumult": "echo tumult 1.0.0; exit 0"}
        )
        self.assertEqual(code, 1)
        self.assertIn("failed at: tumult --version", said)
        self.assertIn("it says: tumult 1.0.0, and not: tumult 9.9.9", said)

    def test_a_slow_network_is_tried_again(self):
        code, said = self.check(env={"STUB_NO_PULL": "fedora", "STUB_PULL_FAILS": "2"})
        self.assertEqual(code, 0, said)
        self.assertEqual(len(self.calls("pull")), 7)
        self.assertEqual(self.sleep.call_count, 2)

    def test_an_image_that_never_comes_is_a_failure_of_the_pull(self):
        code, said = self.check(env={"STUB_NO_PULL": "fedora", "STUB_PULL_FAILS": "9"})
        self.assertEqual(code, 1)
        self.assertIn("✗ Fedora: failed at: docker pull fedora:", said)
        self.assertIn("TLS handshake timeout", said)
        self.assertIn("✓ Alpine, musl", said)
        self.assertEqual(len(self.calls("pull --quiet fedora:")), install.PULLS)
        self.assertEqual(len(self.calls("run")), 7)

    def test_a_container_that_does_not_start_is_no_fault_of_a_program(self):
        code, said = self.check("Alpine", env={"STUB_NO_START": "1"})
        self.assertEqual(code, 1)
        self.assertIn("✗ Alpine, musl: failed at: start the container\n", said)
        self.assertIn("no space left", said)

    def test_an_archive_that_is_cut_short_fails_at_its_step(self):
        write_archives(self.archives, "x86_64-unknown-linux-musl", {})
        name = "tumult-v9.9.9-x86_64-unknown-linux-musl.tar.gz"
        (self.archives / name).write_bytes(b"cut")
        code, said = self.check("Alpine", archives=False)
        self.assertEqual(code, 1)
        self.assertIn(f"failed at: unpack {name}", said)

    def test_a_missing_archive_stops_before_docker_is_asked(self):
        code, said = self.check("Alpine", archives=False)
        self.assertEqual(code, 2)
        self.assertIn("tumult-v9.9.9-x86_64-unknown-linux-musl.tar.gz", said)
        self.assertEqual(self.log.read_text(), "")

    def test_one_distribution_can_be_named_and_an_unknown_one_is_refused(self):
        code, _ = self.check("rocky")
        self.assertEqual((code, len(self.calls("run"))), (0, 2))
        code, said = self.check("Gentoo")
        self.assertEqual(code, 2)
        self.assertIn("Arch, Debian, Fedora, Rocky, Alpine", said)

    def test_a_machine_without_docker_is_told_what_to_install(self):
        code, said = self.check("Alpine", env={"PATH": str(self.archives)})
        self.assertEqual(code, 2)
        self.assertIn("Install Docker", said)


class ImageTests(unittest.TestCase):
    def test_the_five_images_are_pinned_by_their_tag_and_digest(self):
        images = install.images()
        self.assertEqual(list(images), EVERY)
        for image in images.values():
            with self.subTest(image=image):
                self.assertRegex(image, r"^[a-z/]+:[\w.-]+@sha256:[0-9a-f]{64}$")

    def test_a_build_is_named_for_every_archive_of_the_release(self):
        flow = (ROOT / ".github/workflows/release.yml").read_text()
        built = set(re.findall(r"- target: (\S+)", flow))
        checked = {target for builds in install.BUILDS.values() for target in builds}
        self.assertEqual(checked, built)


if __name__ == "__main__":
    unittest.main()
