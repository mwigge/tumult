"""Test helpers for labs: read a compose file and name each broken lab rule."""

from pathlib import Path
from typing import Any

import yaml

LAB_USER = "10001:10001"


def load_compose(path: Path) -> dict[str, Any]:
    return yaml.safe_load(Path(path).read_text())


def published_ports(compose: dict[str, Any]) -> list[str]:
    """Every port a lab publishes on the host, in service order."""
    return [
        port
        for service in compose["services"].values()
        for port in service.get("ports", [])
    ]


def hardening_problems(
    compose: dict[str, Any], *, setup: str | tuple[str, ...] = "setup"
) -> list[str]:
    """Name each hardening rule a lab breaks; an empty list means none.

    Every service drops all capabilities, cannot gain privileges, never runs
    privileged, never shares the host network and never mounts the docker
    socket. Every service but the one-shot `setup`, or each of the setups
    a tuple names, also runs as user 10001 with a read-only root.
    """
    setups = (setup,) if isinstance(setup, str) else setup
    return [
        f"{name}: {problem}"
        for name, service in compose["services"].items()
        for problem in _service_problems(service, name in setups)
    ]


def _service_problems(service: dict[str, Any], is_setup: bool) -> list[str]:
    checks = [
        (bool(service.get("privileged")), "runs privileged"),
        ("ALL" not in service.get("cap_drop", []), "keeps Linux capabilities"),
        (
            "no-new-privileges:true" not in service.get("security_opt", []),
            "can gain privileges",
        ),
        (service.get("network_mode") == "host", "shares the host network"),
        ("docker.sock" in str(service), "mounts the docker socket"),
    ]
    if not is_setup:
        checks.append((service.get("user") != LAB_USER, "does not run as user 10001"))
        checks.append((service.get("read_only") is not True, "has a writable root"))
    return [problem for broken, problem in checks if broken]
