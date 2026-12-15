#!/usr/bin/env python3
"""scripts/lab-reset.py: make lab-reset LAB=<id> starts one lab of the demo
stack again from new, by the services and volumes of the lab table."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/lab-reset.py"
STACK = (
    "compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml"
    " -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml"
)

# A stand-in for docker. It logs each call to STUB_LOG and answers `compose
# ps` with the rows of STUB_PS (a JSON object of service to state), and
# `volume ls` with STUB_VOLUMES. MOCK_DOCKER_FAILS fails a call that holds
# its text.
STUB_DOCKER = r"""
import json
import os
import sys

ARGS = sys.argv[1:]
TEXT = " ".join(ARGS)
with open(os.environ["STUB_LOG"], "a") as log:
    log.write(TEXT + "\n")
fails = os.environ.get("MOCK_DOCKER_FAILS")
if fails and fails in TEXT:
    sys.exit(17)
if "ps" in ARGS and "--format" in ARGS:
    rows = []
    for service, state in json.loads(os.environ.get("STUB_PS", "{}")).items():
        row = {"Service": service, "State": "running", "Health": "", "ExitCode": 0}
        if state.startswith("exited "):
            row.update(State="exited", ExitCode=int(state.split()[1]))
        elif state != "running":
            row["Health"] = state
        rows.append(row)
    print("\n".join(json.dumps(row) for row in rows))
if ARGS[:2] == ["volume", "ls"]:
    print(os.environ.get("STUB_VOLUMES", ""))
"""
UP = {"chaos-setup": "exited 0", "chaos-target": "healthy"}
TOUR = [
    "demo-postgres",
    "demo-postgres-standby",
    "demo-app",
    "demo-sshd",
    "demo-traffic",
]


def run_reset(*args, env=None, table=None, dotenv=True):
    """Run the script in a copy of the repository with the stand-in docker.
    Returns the result and the docker calls, one per line."""
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        repo = root / "repo"
        for name in (
            "scripts/lab-reset.py",
            "labs/labs.json",
            "labs/kit/labkit/__init__.py",
            "labs/kit/labkit/table.py",
        ):
            (repo / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / name, repo / name)
        if table is not None:
            (repo / "labs/labs.json").write_text(json.dumps(table))
        if dotenv:
            (repo / ".env").write_text("KRONIKA_BOOTSTRAP_TOKEN=kro_test\n")
        stub = root / "bin"
        stub.mkdir()
        (stub / "docker").write_text(f"#!{sys.executable}\n{STUB_DOCKER}")
        (stub / "docker").chmod(0o755)
        log = root / "calls.log"
        log.write_text("")
        result = subprocess.run(
            [sys.executable, str(repo / "scripts/lab-reset.py"), *args],
            cwd=root,
            env={
                "PATH": f"{stub}:{os.environ['PATH']}",
                "STUB_LOG": str(log),
                "STUB_PS": json.dumps(UP),
                "LAB_RESET_WAIT": "0",
                **(env or {}),
            },
            capture_output=True,
            text=True,
            timeout=30,
        )
        return result, log.read_text()


def table_with_chaos_volume():
    table = json.loads((ROOT / "labs/labs.json").read_text())
    table["labs"][1]["volumes"] = ["chaos-data"]
    return table


# The services and the volumes of the performance lab, the DR lab and the
# chaos lab, which the resilience lab uses.
USED = [
    "shop",
    "dr-setup",
    "lab-pg-primary",
    "lab-pg-standby",
    "dr-orders",
    "chaos-setup",
    "chaos-target",
]
USED_VOLUMES = ["dr-primary-data", "dr-standby-data"]


def table_with_a_lab_that_uses_others():
    """The lab table with a lab that owns no service and uses the targets of
    the performance lab, the DR lab and the chaos lab, as the resilience lab
    does."""
    table = json.loads((ROOT / "labs/labs.json").read_text())
    table["labs"] = [lab for lab in table["labs"] if lab["id"] != "resilience"]
    table["labs"].append(
        {
            "id": "resilience",
            "path": "resilience",
            "kind": "predict",
            "environment": "lab",
            "services": [],
            "uses": ["perf", "dr", "chaos"],
            "volumes": [],
            "reset": [],
            "check": [],
        }
    )
    return table


class LabResetTests(unittest.TestCase):
    def test_a_lab_that_uses_other_labs_starts_their_targets_again_from_new(self):
        ready = {name: "healthy" for name in USED} | {
            "dr-setup": "exited 0",
            "chaos-setup": "exited 0",
        }
        result, calls = run_reset(
            "resilience",
            table=table_with_a_lab_that_uses_others(),
            env={"STUB_PS": json.dumps(ready)},
        )
        # The resilience lab of the table resets the same way.
        again, same = run_reset("resilience", env={"STUB_PS": json.dumps(ready)})
        self.assertEqual((again.returncode, same), (0, calls))
        self.assertEqual(result.returncode, 0, result.stderr)
        services = " ".join(USED)
        lines = calls.splitlines()
        self.assertEqual(lines[0], f"{STACK} rm --stop --force --volumes {services}")
        self.assertIn(f"{STACK} up --detach {services}", lines)
        for volume in USED_VOLUMES:
            self.assertIn(f"label=com.docker.compose.volume={volume}", calls)
        self.assertIn(
            "The resilience lab uses the targets of the perf, dr and chaos labs.",
            result.stdout,
        )
        self.assertIn(
            "Resetting the resilience lab: shop, dr-setup, lab-pg-primary, "
            "lab-pg-standby, dr-orders, chaos-setup and chaos-target start again "
            "from new.",
            result.stdout,
        )

    def test_it_removes_and_starts_the_services_of_the_lab_and_waits_for_them(self):
        result, calls = run_reset("chaos")
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = calls.splitlines()
        self.assertEqual(
            lines[:2],
            [
                f"{STACK} rm --stop --force --volumes chaos-setup chaos-target",
                f"{STACK} up --detach chaos-setup chaos-target",
            ],
        )
        self.assertIn(f"{STACK} ps --all --format json chaos-setup chaos-target", lines)
        self.assertIn(
            "Resetting the chaos lab: chaos-setup and chaos-target start again "
            "from new.",
            result.stdout,
        )
        self.assertIn(
            "The chaos lab is up again: chaos-setup exited 0, chaos-target "
            "healthy. Krönika keeps every run.",
            result.stdout,
        )

    def test_the_tour_starts_the_demo_system_of_its_lessons_again(self):
        ready = {name: "healthy" for name in TOUR}
        result, calls = run_reset("tour", env={"STUB_PS": json.dumps(ready)})
        self.assertEqual(result.returncode, 0, result.stderr)
        services = " ".join(TOUR)
        self.assertEqual(
            calls.splitlines()[:2],
            [
                f"{STACK} rm --stop --force --volumes {services}",
                f"{STACK} up --detach {services}",
            ],
        )

    def test_it_removes_the_named_volumes_of_the_lab_by_the_labels_of_the_stack(
        self,
    ):
        result, calls = run_reset(
            "chaos",
            table=table_with_chaos_volume(),
            env={"STUB_VOLUMES": "tumult-demo_chaos-data"},
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        # After the containers that mount it are gone, before the new ones.
        self.assertEqual(
            calls.splitlines()[:4],
            [
                f"{STACK} rm --stop --force --volumes chaos-setup chaos-target",
                "volume ls --quiet"
                " --filter label=com.docker.compose.project=tumult-demo"
                " --filter label=com.docker.compose.volume=chaos-data",
                "volume rm tumult-demo_chaos-data",
                f"{STACK} up --detach chaos-setup chaos-target",
            ],
        )

    def test_a_volume_the_stack_does_not_have_yet_is_left_alone(self):
        result, calls = run_reset("chaos", table=table_with_chaos_volume())
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("volume rm", calls)

    def test_an_unknown_lab_names_the_labs_and_changes_nothing(self):
        result, calls = run_reset("storm")
        self.assertEqual(result.returncode, 2)
        self.assertEqual(
            result.stderr.strip(),
            "There is no lab 'storm'. The labs: tour, chaos, perf, dr, resilience.",
        )
        self.assertEqual(calls, "")

    def test_no_lab_names_the_command_and_the_labs(self):
        result, calls = run_reset("")
        self.assertEqual(result.returncode, 2)
        self.assertEqual(
            result.stderr.strip(),
            "Name the lab to reset: make lab-reset LAB=<id>. The labs: tour, chaos, "
            "perf, dr, resilience.",
        )
        self.assertEqual(calls, "")

    def test_a_stack_that_make_demo_has_not_set_up_is_left_alone(self):
        result, calls = run_reset("chaos", dotenv=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn(
            "The demo stack has no .env yet. Start it with make demo", result.stderr
        )
        self.assertEqual(calls, "")

    def test_a_service_that_does_not_come_up_fails_and_names_its_logs(self):
        down = {"chaos-setup": "exited 0", "chaos-target": "unhealthy"}
        result, _ = run_reset("chaos", env={"STUB_PS": json.dumps(down)})
        self.assertEqual(result.returncode, 1)
        self.assertIn("chaos-target is unhealthy", result.stderr)
        self.assertIn(f"docker {STACK} logs chaos-target", result.stderr)
        self.assertNotIn("is up again", result.stdout)

    def test_a_service_the_stack_does_not_have_fails_the_reset(self):
        only_setup = {"chaos-setup": "exited 0"}
        result, _ = run_reset("chaos", env={"STUB_PS": json.dumps(only_setup)})
        self.assertEqual(result.returncode, 1)
        self.assertIn("chaos-target is missing", result.stderr)

    def test_a_setup_that_ends_with_an_error_fails_the_reset(self):
        broken = {"chaos-setup": "exited 1", "chaos-target": "healthy"}
        result, _ = run_reset(
            "chaos", env={"STUB_PS": json.dumps(broken), "LAB_RESET_WAIT": "60"}
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn("chaos-setup is exited 1", result.stderr)

    def test_a_docker_step_that_fails_stops_the_reset(self):
        result, calls = run_reset("chaos", env={"MOCK_DOCKER_FAILS": " rm --stop"})
        self.assertEqual(result.returncode, 1)
        self.assertNotIn(" up ", calls)
        self.assertIn("docker compose rm ended with 17", result.stderr)

    def test_the_makefile_runs_it_with_the_lab_of_the_command_line(self):
        with tempfile.TemporaryDirectory() as directory:
            shutil.copy(ROOT / "Makefile", Path(directory) / "Makefile")
            shown = subprocess.run(
                ["make", "-n", "--no-print-directory", "-C", directory]
                + ["lab-reset", "LAB=chaos"],
                capture_output=True,
                text=True,
                timeout=30,
                check=True,
            ).stdout
        self.assertEqual(shown.strip(), 'python3 scripts/lab-reset.py "chaos"')

    def test_it_drives_the_compose_project_of_the_makefile(self):
        makefile = (ROOT / "Makefile").read_text()
        command = re.search(r"(?m)^COMPOSE_DEMO\s*=\s*(.+)$", makefile)[1]
        self.assertEqual(command, f"docker {STACK}")


if __name__ == "__main__":
    unittest.main()
