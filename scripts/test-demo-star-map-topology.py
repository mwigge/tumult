#!/usr/bin/env python3
"""The topology the web UI demo declares (demo/kronika/topology.toml) covers
both demos: every system a demo experiment tests is a service of the file,
the services and dependencies of the `make demo` stack
(demo/topology/topology.toml) are in it unchanged, and the seed of the web
UI demo sends the file to the daemon."""

import re
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DECLARED = ROOT / "demo" / "kronika" / "topology.toml"
STACK = ROOT / "demo" / "topology" / "topology.toml"
EXPERIMENT_DIRS = (
    ROOT / "demo" / "kronika" / "experiments",
    ROOT / "demo" / "experiments",
)
COMPOSE = ROOT / "docker" / "docker-compose.kronika.yml"
# The target of an experiment: the `system` line of its `target` block.
TARGET_SYSTEM = re.compile(r"^target:\n(?:  .*\n)*?  system: *(\S+)", re.MULTILINE)


def services(path):
    """The services of a topology file, by name."""
    with open(path, "rb") as file:
        return {service["name"]: service for service in tomllib.load(file)["service"]}


def target_system(experiment):
    found = TARGET_SYSTEM.search(experiment.read_text())
    return found.group(1) if found else None


class DemoStarMapTopologyTests(unittest.TestCase):
    def setUp(self):
        self.declared = services(DECLARED)

    def test_every_demo_experiment_targets_a_declared_service(self):
        experiments = [
            path
            for directory in EXPERIMENT_DIRS
            for path in sorted(directory.glob("*.toon"))
        ]
        self.assertGreaterEqual(len(experiments), 21, "the experiments of both demos")
        for experiment in experiments:
            with self.subTest(experiment=experiment.name):
                system = target_system(experiment)
                self.assertIsNotNone(system, "the experiment names its target system")
                self.assertIn(system, self.declared)

    def test_the_stack_of_make_demo_is_declared_unchanged(self):
        for name, service in services(STACK).items():
            with self.subTest(service=name):
                self.assertEqual(self.declared.get(name), service)

    def test_every_dependency_is_a_declared_service(self):
        for name, service in self.declared.items():
            for dependency in service.get("depends_on", []):
                with self.subTest(service=name, dependency=dependency):
                    self.assertIn(dependency, self.declared)

    def test_no_service_is_alone(self):
        # A service with no edge is a dot beside the map, not a topology.
        linked = set()
        for name, service in self.declared.items():
            for dependency in service.get("depends_on", []):
                linked.update((name, dependency))
        alone = sorted(set(self.declared) - linked)
        # demo-sshd and demo-runner are reached by the runner, not by a service.
        self.assertEqual(alone, ["demo-runner", "demo-sshd"])

    def test_the_seed_sends_the_file_to_the_daemon(self):
        compose = COMPOSE.read_text()
        self.assertIn("../demo/kronika/topology.toml:/topology.toml:ro", compose)
        self.assertRegex(
            compose, r'curl -sf -X POST "\$\$API/topology".*@/topology\.toml'
        )


if __name__ == "__main__":
    unittest.main()
