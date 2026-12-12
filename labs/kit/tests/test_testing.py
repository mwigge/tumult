"""Test helpers find each broken lab rule in a compose file."""

import copy

import pytest

from labkit.testing import hardening_problems, load_compose, published_ports

HARDENED = {
    "user": "10001:10001",
    "read_only": True,
    "cap_drop": ["ALL"],
    "security_opt": ["no-new-privileges:true"],
}
COMPOSE = {
    "services": {
        "setup": {
            "user": "0:0",
            "cap_drop": ["ALL"],
            "security_opt": ["no-new-privileges:true"],
        },
        "lab": dict(HARDENED, ports=["127.0.0.1:${LAB_PORT:-8091}:8000"]),
        "target": dict(HARDENED),
    }
}


def broken(change):
    value = copy.deepcopy(COMPOSE)
    change(value["services"]["lab"])
    return value


def test_a_hardened_lab_has_no_problems_and_setup_may_run_as_root():
    assert hardening_problems(COMPOSE) == []


def test_a_lab_may_name_more_than_one_one_shot_setup():
    two = copy.deepcopy(COMPOSE)
    two["services"]["users"] = dict(two["services"]["setup"])
    assert hardening_problems(two) == [
        "users: does not run as user 10001",
        "users: has a writable root",
    ]
    assert hardening_problems(two, setup=("setup", "users")) == []


@pytest.mark.parametrize(
    "change,problem",
    [
        (lambda s: s.update(privileged=True), "lab: runs privileged"),
        (lambda s: s.pop("cap_drop"), "lab: keeps Linux capabilities"),
        (lambda s: s.update(security_opt=[]), "lab: can gain privileges"),
        (lambda s: s.update(network_mode="host"), "lab: shares the host network"),
        (
            lambda s: s.update(volumes=["/var/run/docker.sock:/s"]),
            "lab: mounts the docker socket",
        ),
        (lambda s: s.update(user="0:0"), "lab: does not run as user 10001"),
        (lambda s: s.pop("read_only"), "lab: has a writable root"),
    ],
)
def test_each_broken_rule_is_named(change, problem):
    assert hardening_problems(broken(change)) == [problem]


def test_published_ports_lists_every_service_port():
    assert published_ports(COMPOSE) == ["127.0.0.1:${LAB_PORT:-8091}:8000"]


def test_load_compose_reads_yaml(tmp_path):
    path = tmp_path / "docker-compose.yml"
    path.write_text("services:\n  lab:\n    ports: ['127.0.0.1:8091:8000']\n")
    assert published_ports(load_compose(path)) == ["127.0.0.1:8091:8000"]
