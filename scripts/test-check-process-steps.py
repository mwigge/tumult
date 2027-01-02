#!/usr/bin/env python3
"""Tests for scripts/check-process-steps.py: the count of free process
steps per group and place does not go up, and the moved groups stay at
zero."""

import importlib.util
import json
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-process-steps.py")
_spec = importlib.util.spec_from_file_location("check_process_steps", SCRIPT)
counter = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(counter)

KEPT = "Windows service query (tumult-windows has no such function)"

EXPERIMENT = """title: one of each
method[3]:
  - name: health
    activity_type: probe
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "{command}"
      timeout_s: 5.0
  - name: native
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://demo-app:8080/health"
  - name: service
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "sc query MyService"
"""

# A step a lab builds in Python, as a dict.
PYTHON_STEP = """STEP = {{
    {quote}name{quote}: {quote}probe{quote},
    {quote}provider{quote}: {{{quote}type{quote}: {quote}process{quote}, {quote}path{quote}: {quote}sh{quote}}},
}}
"""


def steps(text, name="examples/one.toon"):
    found = list(counter.steps_of(name, text))
    for step in found:
        step["place"] = counter.place_of(step["file"])
        step["group"] = counter.group_of(step)
    return found


def git_tree(folder, files):
    for name, text in files.items():
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    subprocess.run(["git", "init", "-q", str(folder)], check=True)
    subprocess.run(["git", "-C", str(folder), "add", "."], check=True)


class StepsOfTest(unittest.TestCase):
    def test_it_finds_each_process_step_and_no_native_step(self):
        found = steps(EXPERIMENT.format(command="curl -sf http://demo-app:8080/health"))

        self.assertEqual([step["line"] for step in found], [6, 21])
        self.assertEqual(found[0]["path"], "sh")
        self.assertIn("curl -sf", found[0]["args"])

    def test_a_curl_step_is_an_http_check_and_a_moved_group(self):
        found = steps(EXPERIMENT.format(command="curl -sf http://demo-app:8080/health"))

        self.assertEqual(found[0]["group"], "HTTP check")
        self.assertIn("HTTP check", counter.MOVED)

    def test_a_kept_group_wins_over_a_moved_one(self):
        found = steps(EXPERIMENT.format(command="sleep 1"))

        self.assertEqual(found[0]["group"], "sleep or hold")
        self.assertEqual(found[1]["group"], KEPT)
        self.assertNotIn(KEPT, counter.MOVED)

    def test_a_container_stop_or_start_is_container_control_and_moved(self):
        for command in ("docker stop my-dependency-container", "docker start demo-app"):
            found = steps(EXPERIMENT.format(command=command))

            self.assertEqual(found[0]["group"], "container control", command)
            self.assertIn("container control", counter.MOVED)

    def test_the_groups_with_a_tool_of_tumult_are_moved(self):
        for group in (
            "tumult's own command",
            "remote shell (ssh)",
            "load tool",
            "container fault (pumba)",
            "database question",
            "redis",
            "kafka question or start",
            "host network",
        ):
            self.assertIn(group, counter.MOVED)

    def test_a_step_that_was_kept_and_has_a_tool_now_is_in_a_moved_group(self):
        for command in (
            "sudo tc qdisc del dev lo root && echo reset",
            "docker exec docker-mysql-1 mysql -uroot -N -e 'SELECT 1'",
            "docker run --rm ghcr.io/alexei-led/pumba:1.6.0 stress"
            " --stress-image tumult-sshd:lab --pull-image=false demo-app",
            "docker run --rm --name tumult-ramp-netem ghcr.io/alexei-led/pumba:1.6.0"
            " netem -d 115s demo-postgres",
            "docker stop tumult-ramp-netem 2>/dev/null || true",
            "exec 3<>/dev/tcp/127.0.0.1/16379",
            "id=9; curl -s http://127.0.0.1:8080/checkout/$id",
        ):
            group = steps(EXPERIMENT.format(command=command))[0]["group"]

            self.assertIn(group, counter.MOVED, command)

    def test_the_files_a_user_runs_first_take_no_process_step(self):
        for place in ("examples", "gamedays", "templates", "demo"):
            with self.subTest(place=place):
                found = counter.problems({KEPT: {place: 1}}, {KEPT: {place: 1}})

                self.assertEqual(len(found), 1)
                self.assertIn("runs only the tools Tumult provides", found[0])

    def test_a_step_with_more_spaces_after_type_is_counted(self):
        text = EXPERIMENT.replace(
            '      type: process\n      path: sh\n      arguments[2]: "-c", "sc query',
            '      type:  process\n      path: sh\n      arguments[2]: "-c", "sc query',
        )
        text = text.replace("type: process", "type:\tprocess", 1)

        found = steps(text.format(command="sleep 1"))

        self.assertEqual([step["line"] for step in found], [6, 21])

    def test_a_lab_path_after_a_lab_value_is_kept(self):
        text = EXPERIMENT.replace(
            '"-c", "{command}"', "${helper}, health, ${orders}"
        ).replace("path: sh", "path: ${python}")

        found = steps(text, "dr-lab/drlab/experiments/one.toon")

        self.assertEqual(
            found[0]["group"], "lab step that puts a path after a lab value"
        )
        self.assertEqual(found[0]["place"], "labs")

    def test_a_step_of_a_recorded_run_is_a_test_of_the_process_provider(self):
        found = steps(
            EXPERIMENT.format(command="cat state"),
            "tumult-test-utils/recorded/experiments/one.toon",
        )

        self.assertEqual(found[0]["place"], "test data")
        self.assertTrue(found[0]["group"].startswith("tests of the process provider"))

    def test_a_step_of_the_forecast_proof_is_kept_under_the_proofs_own_entry(self):
        text = EXPERIMENT.replace(
            '"-c", "{command}"', '"@PROOF_DIR@/probe.sh", "@STATE_DIR@", "2", "20"'
        )

        kept = steps(text, "scripts/proof/rip-phase3-forecast/latency-fault.toon.in")
        other = steps(text, "scripts/proof/rip-phase4/checkout.toon.in")

        self.assertEqual(kept[0]["group"], "proof harness with its own operator entry")
        self.assertEqual(kept[0]["place"], "proofs+shots")
        self.assertEqual(other[0]["group"], "local file work")

    def test_a_measure_of_the_chaos_lab_moved_as_its_fault_call_did(self):
        def group(command):
            text = EXPERIMENT.replace('"-c", "{command}"', f'${{helper}}, "{command}"')
            return steps(text, "chaos-lab/agent/experiments/one.toon")[0]["group"]

        self.assertEqual(group("during"), "HTTP check")
        self.assertEqual(group("inject"), "lab control call (HTTP POST)")

    def test_an_own_script_is_kept_only_on_the_pages_that_explain_its_layer(self):
        group = (
            "own script of a user (the page shows the key layer, which such a"
            " step needs)"
        )
        step = {"path": "/usr/local/bin/queue-length", "args": ""}
        for page in ("add-an-outside-check", "experiment-format"):
            self.assertEqual(
                counter.group_of({**step, "file": f"docs/guides/{page}.md"}), group
            )
        self.assertEqual(
            counter.group_of({**step, "file": "docs/guides/other.md"}), "UNSORTED"
        )
        self.assertEqual(
            counter.group_of(
                {
                    "file": "docs/guides/experiment-format.md",
                    "path": "/usr/local/bin/other",
                    "args": "",
                }
            ),
            "UNSORTED",
        )

    def test_a_step_no_group_knows_is_unsorted(self):
        found = steps(EXPERIMENT.format(command="frobnicate"))

        self.assertEqual(found[0]["group"], "UNSORTED")


class ProblemsTest(unittest.TestCase):
    HELD = {"local worker process": {"docs": 2}}

    def test_a_count_at_or_under_the_held_count_passes(self):
        self.assertEqual(
            counter.problems({"local worker process": {"docs": 2}}, self.HELD), []
        )
        self.assertEqual(
            counter.problems({"local worker process": {"docs": 1}}, self.HELD), []
        )

    def test_a_count_over_the_held_count_fails(self):
        found = counter.problems({"local worker process": {"docs": 3}}, self.HELD)

        self.assertEqual(found, ["local worker process in docs: 3 steps, at most 2"])

    def test_a_new_place_for_a_group_fails(self):
        found = counter.problems({"local worker process": {"test data": 1}}, self.HELD)

        self.assertEqual(
            found, ["local worker process in test data: 1 steps, at most 0"]
        )

    def test_one_step_of_a_moved_group_fails_even_when_it_is_held(self):
        held = {"HTTP check": {"docs": 5}}

        found = counter.problems({"HTTP check": {"docs": 1}}, held)

        self.assertEqual(len(found), 1)
        self.assertIn("use tumult-http", found[0])

    def test_a_lab_step_that_moved_to_tumult_http_fails_even_when_it_is_held(self):
        group = "lab step that puts a path after a lab value"
        held = {group: {"test data": 5}}

        found = counter.problems({group: {"test data": 1}}, held)

        self.assertEqual(len(found), 1)
        self.assertIn("use tumult-http", found[0])

    def test_any_step_in_a_place_cleared_of_process_steps_fails_even_when_held(
        self,
    ):
        held = {"database change": {"labs": 3}, "local file work": {"docs": 2}}

        found = counter.problems(
            {"database change": {"labs": 1}, "local file work": {"docs": 2}}, held
        )

        self.assertEqual(
            found,
            [
                "database change in labs: 1 steps; labs runs only the tools Tumult"
                " provides"
            ],
        )

    def test_a_step_in_the_kronika_demo_fails_as_it_runs_only_tumults_tools(self):
        group = "local worker process"
        held = {group: {"kronika demo": 16}}

        found = counter.problems({group: {"kronika demo": 1}}, held)

        self.assertEqual(
            found,
            [
                f"{group} in kronika demo: 1 steps; kronika demo runs only the"
                " tools Tumult provides"
            ],
        )

    def test_unsorted_steps_fail(self):
        found = counter.problems({"UNSORTED": {"docs": 2}}, {"UNSORTED": {"docs": 2}})

        self.assertEqual(found, ["2 steps match no group"])


class CheckTest(unittest.TestCase):
    def run_check(self, command, held):
        with tempfile.TemporaryDirectory() as folder:
            tree = Path(folder) / "tree"
            git_tree(tree, {"docs/one.toon": EXPERIMENT.format(command=command)})
            counts = Path(folder) / "counts.json"
            counts.write_text(json.dumps(held), encoding="utf-8")
            kept, counter.COUNTS = counter.COUNTS, counts
            try:
                return counter.main(["--tree", str(tree), "--check"])
            finally:
                counter.COUNTS = kept

    def test_a_tree_within_its_counts_passes(self):
        held = {KEPT: {"docs": 1}, "local worker process": {"docs": 1}}

        self.assertEqual(self.run_check("pkill -f worker", held), 0)

    def test_a_tree_with_a_curl_step_fails(self):
        held = {KEPT: {"docs": 1}}

        self.assertEqual(self.run_check("curl -sf http://x/health", held), 1)

    def test_a_tree_with_a_redis_cli_step_fails(self):
        held = {KEPT: {"docs": 1}, "redis": {"docs": 1}}

        self.assertEqual(self.run_check("redis-cli ping", held), 1)

    def test_the_tests_of_this_script_are_not_counted(self):
        with tempfile.TemporaryDirectory() as folder:
            tree = Path(folder) / "tree"
            text = EXPERIMENT.format(command="curl -sf http://x/health")
            git_tree(tree, {"scripts/test-check-process-steps.py": text})
            counts = Path(folder) / "counts.json"
            counts.write_text("{}", encoding="utf-8")
            kept, counter.COUNTS = counter.COUNTS, counts
            try:
                self.assertEqual(counter.main(["--tree", str(tree), "--check"]), 0)
            finally:
                counter.COUNTS = kept

    def check_tree(self, files):
        with tempfile.TemporaryDirectory() as folder:
            tree = Path(folder) / "tree"
            git_tree(tree, files)
            counts = Path(folder) / "counts.json"
            counts.write_text("{}", encoding="utf-8")
            kept, counter.COUNTS = counter.COUNTS, counts
            try:
                return counter.main(["--tree", str(tree), "--check"])
            finally:
                counter.COUNTS = kept

    def test_a_process_step_a_lab_writes_in_python_fails(self):
        for name in [
            "chaos-lab/agent/plan.py",
            "labs/kit/labkit/hooks.py",
            "dr-lab/drlab/engine.py",
            "perf-lab/tests/helpers.py",
        ]:
            with self.subTest(name=name):
                step = PYTHON_STEP.format(quote='"')
                self.assertEqual(self.check_tree({name: step}), 1)
                self.assertEqual(
                    self.check_tree({name: PYTHON_STEP.format(quote="'")}), 1
                )

    def test_a_process_step_a_lab_writes_in_python_in_any_layout_fails(self):
        layouts = {
            "keys on lines of their own": (
                'STEP = {\n    "provider": {\n        "type":\n'
                '            "process",\n        "path": "sh",\n    },\n}\n'
            ),
            "dict with keywords": 'STEP = dict(type="process", path="sh")\n',
            "a constant of the module": (
                'KIND = "process"\nSTEP = {"type": KIND, "path": "sh"}\n'
            ),
            "a constant in dict()": 'KIND = "process"\nSTEP = dict(type=KIND)\n',
        }
        for layout, text in layouts.items():
            with self.subTest(layout=layout):
                self.assertEqual(self.check_tree({"dr-lab/drlab/engine.py": text}), 1)

    def test_a_python_source_that_does_not_parse_fails(self):
        self.assertEqual(self.check_tree({"dr-lab/drlab/engine.py": "def (:\n"}), 1)

    def test_a_native_step_a_lab_writes_in_python_passes(self):
        native = PYTHON_STEP.format(quote='"').replace('"process"', '"native"')

        self.assertEqual(self.check_tree({"dr-lab/drlab/engine.py": native}), 0)

    def test_a_python_process_step_outside_the_labs_is_not_counted_as_a_lab_one(
        self,
    ):
        step = PYTHON_STEP.format(quote='"')

        self.assertEqual(self.check_tree({"tools/plan.py": step}), 0)

    def test_the_held_counts_of_this_tree_hold_no_moved_group(self):
        held = json.loads(counter.COUNTS.read_text(encoding="utf-8"))

        self.assertEqual(sorted(set(held) & set(counter.MOVED)), [])
        self.assertNotIn("UNSORTED", held)


if __name__ == "__main__":
    unittest.main()
