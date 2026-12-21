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

ANY_STATE = "container step that takes any state"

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
  - name: unpause
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "docker unpause demo-app 2>/dev/null || true"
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
        self.assertEqual(found[1]["group"], ANY_STATE)
        self.assertNotIn(ANY_STATE, counter.MOVED)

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

    def test_a_step_with_no_exact_move_is_kept_with_its_reason(self):
        kept = {
            "sudo tc qdisc del dev lo root && echo reset": "tc through sudo",
            "docker exec docker-mysql-1 mysql -uroot -N -e 'SELECT 1'": "MySQL",
            "docker run --rm ghcr.io/alexei-led/pumba:1.6.0 stress"
            " --stress-image tumult-sshd:lab --pull-image=false demo-app": "Pumba stress",
            "docker run --rm --name tumult-ramp-netem ghcr.io/alexei-led/pumba:1.6.0"
            " netem -d 115s demo-postgres": "Pumba run by name",
        }
        for command, reason in kept.items():
            group = steps(EXPERIMENT.format(command=command))[0]["group"]

            self.assertTrue(group.startswith(reason), f"{command}: {group}")
            self.assertNotIn(group, counter.MOVED)

    def test_a_step_with_more_spaces_after_type_is_counted(self):
        text = EXPERIMENT.replace(
            '      type: process\n      path: sh\n      arguments[2]: "-c", "docker',
            '      type:  process\n      path: sh\n      arguments[2]: "-c", "docker',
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

    def test_a_step_no_group_knows_is_unsorted(self):
        found = steps(EXPERIMENT.format(command="frobnicate"))

        self.assertEqual(found[0]["group"], "UNSORTED")


class ProblemsTest(unittest.TestCase):
    HELD = {"local worker process": {"examples": 2}}

    def test_a_count_at_or_under_the_held_count_passes(self):
        self.assertEqual(
            counter.problems({"local worker process": {"examples": 2}}, self.HELD), []
        )
        self.assertEqual(
            counter.problems({"local worker process": {"examples": 1}}, self.HELD), []
        )

    def test_a_count_over_the_held_count_fails(self):
        found = counter.problems({"local worker process": {"examples": 3}}, self.HELD)

        self.assertEqual(
            found, ["local worker process in examples: 3 steps, at most 2"]
        )

    def test_a_new_place_for_a_group_fails(self):
        found = counter.problems({"local worker process": {"demo": 1}}, self.HELD)

        self.assertEqual(found, ["local worker process in demo: 1 steps, at most 0"])

    def test_one_step_of_a_moved_group_fails_even_when_it_is_held(self):
        held = {"HTTP check": {"demo": 5}}

        found = counter.problems({"HTTP check": {"demo": 1}}, held)

        self.assertEqual(len(found), 1)
        self.assertIn("use tumult-http", found[0])

    def test_unsorted_steps_fail(self):
        found = counter.problems({"UNSORTED": {"docs": 2}}, {"UNSORTED": {"docs": 2}})

        self.assertEqual(found, ["2 steps match no group"])


class CheckTest(unittest.TestCase):
    def run_check(self, command, held):
        with tempfile.TemporaryDirectory() as folder:
            tree = Path(folder) / "tree"
            git_tree(tree, {"examples/one.toon": EXPERIMENT.format(command=command)})
            counts = Path(folder) / "counts.json"
            counts.write_text(json.dumps(held), encoding="utf-8")
            kept, counter.COUNTS = counter.COUNTS, counts
            try:
                return counter.main(["--tree", str(tree), "--check"])
            finally:
                counter.COUNTS = kept

    def test_a_tree_within_its_counts_passes(self):
        held = {ANY_STATE: {"examples": 1}, "local worker process": {"examples": 1}}

        self.assertEqual(self.run_check("pkill -f worker", held), 0)

    def test_a_tree_with_a_curl_step_fails(self):
        held = {ANY_STATE: {"examples": 1}}

        self.assertEqual(self.run_check("curl -sf http://x/health", held), 1)

    def test_a_tree_with_a_redis_cli_step_fails(self):
        held = {ANY_STATE: {"examples": 1}, "redis": {"examples": 1}}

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

    def test_the_held_counts_of_this_tree_hold_no_moved_group(self):
        held = json.loads(counter.COUNTS.read_text(encoding="utf-8"))

        self.assertEqual(sorted(set(held) & set(counter.MOVED)), [])
        self.assertNotIn("UNSORTED", held)


if __name__ == "__main__":
    unittest.main()
