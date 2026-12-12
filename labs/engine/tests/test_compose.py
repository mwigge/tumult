"""docker/docker-compose.labs.yml: the labs shell and the chaos target in the
one demo stack."""

from pathlib import Path

import pytest

from labkit.testing import hardening_problems, load_compose, published_ports

REPO = Path(__file__).resolve().parents[3]
LABS = REPO / "docker/docker-compose.labs.yml"
STACK = [
    REPO / "docker/docker-compose.demo.yml",
    REPO / "docker/docker-compose.kronika.yml",
]
MIB = {"M": 1, "G": 1024}


@pytest.fixture(scope="module")
def compose():
    return load_compose(LABS)


def mib(value: str) -> int:
    return int(value[:-1]) * MIB[value[-1]]


def test_the_labs_are_part_of_the_one_demo_project(compose):
    assert compose["name"] == "tumult-demo"
    assert set(compose["services"]) == {"labs", "chaos-target", "chaos-setup"}


def test_every_lab_service_has_a_name_no_other_file_of_the_stack_has(compose):
    # Compose merges services of the same name across the files of a project.
    others = {name for path in STACK for name in load_compose(path)["services"]}
    assert not set(compose["services"]) & others


def test_only_the_shell_is_published_and_only_on_loopback_8088(compose):
    assert published_ports(compose) == ["127.0.0.1:8088:8000"]
    assert compose["services"]["labs"]["ports"] == ["127.0.0.1:8088:8000"]


def test_no_lab_service_mounts_the_docker_socket(compose):
    assert "docker.sock" not in LABS.read_text()
    for name, service in compose["services"].items():
        for volume in service.get("volumes", []):
            assert "docker" not in str(volume), name


def test_every_lab_service_keeps_the_chaos_lab_hardening(compose):
    assert hardening_problems(compose, setup="chaos-setup") == []


def test_every_lab_service_has_limits_of_memory_cpu_and_processes(compose):
    limits = {}
    for name, service in compose["services"].items():
        resources = service["deploy"]["resources"]["limits"]
        assert float(resources["cpus"]) > 0, name
        # Compose refuses pids_limit next to deploy limits, so pids live there.
        assert "pids_limit" not in service, name
        assert int(resources["pids"]) > 0, name
        limits[name] = mib(resources["memory"])
    assert limits == {"labs": 768, "chaos-target": 128, "chaos-setup": 64}


def test_the_stack_stays_on_its_one_network(compose):
    assert "networks" not in compose
    for name, service in compose["services"].items():
        assert "networks" not in service, name
    assert compose["services"]["chaos-setup"]["network_mode"] == "none"


def test_the_shell_is_the_labs_image_built_from_the_workspace(compose):
    build = compose["services"]["labs"]["build"]
    assert build["context"] == ".."
    assert build["dockerfile"] == "labs/engine/Dockerfile"
    assert build["additional_contexts"] == {
        "kit": "../labs/kit",
        "chaos": "../chaos-lab",
    }


def test_the_shell_reaches_the_chaos_target_with_the_token_of_the_setup(compose):
    labs = compose["services"]["labs"]
    target = compose["services"]["chaos-target"]
    assert labs["environment"]["LAB_TARGET_URL"] == "http://chaos-target:5000"
    assert labs["environment"]["LAB_DATA_DIR"] == "/data/chaos"
    assert labs["environment"]["LAB_CONTROL_TOKEN_FILE"] == "/control/token"
    assert target["environment"]["LAB_CONTROL_TOKEN_FILE"] == "/control/token"
    assert "lab-control:/control:ro" in labs["volumes"]
    assert "lab-control:/control:ro" in target["volumes"]
    assert "lab-control:/control" in compose["services"]["chaos-setup"]["volumes"]
    assert "ports" not in target
    # The same teaching API as the standalone chaos lab.
    assert target["build"] == "../chaos-lab/targets/api"
    assert labs["depends_on"] == {
        "chaos-setup": {"condition": "service_completed_successfully"},
        "chaos-target": {"condition": "service_healthy"},
    }


def test_the_shell_reports_healthy_on_its_open_health_check(compose):
    test = " ".join(compose["services"]["labs"]["healthcheck"]["test"])
    assert "http://127.0.0.1:8000/api/health" in test
