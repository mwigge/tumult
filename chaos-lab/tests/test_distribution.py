"""Runnable container topology must preserve the local sandbox boundary."""

import importlib.util
import re
from pathlib import Path

from labkit.testing import hardening_problems, load_compose, published_ports

ROOT = Path(__file__).parents[1]


def compose():
    return load_compose(ROOT / "docker-compose.yml")


def test_only_browser_port_is_published_and_it_is_loopback():
    assert published_ports(compose()) == ["127.0.0.1:${LAB_PORT:-8089}:8000"]


def test_no_host_authority_and_unprivileged_runtime():
    assert hardening_problems(compose()) == []


def test_lab_image_takes_the_shared_kit_from_a_named_build_context():
    build = compose()["services"]["lab"]["build"]
    assert build["context"] == "."
    assert build["additional_contexts"] == {"kit": "../labs/kit"}
    assert (ROOT / "../labs/kit/labkit/__init__.py").is_file()
    dockerfile = (ROOT / "agent/Dockerfile").read_text()
    assert "COPY --from=kit labkit/ /app/labkit/" in dockerfile
    ignored = (ROOT / "../labs/kit/.dockerignore").read_text().split()
    assert {"tests", "**/__pycache__"} <= set(ignored)


def test_target_has_no_internet_and_requires_private_control_token():
    value = compose()
    assert value["networks"]["sandbox"]["internal"] is True
    target = value["services"]["target"]
    assert target["networks"] == ["sandbox"]
    assert target["environment"]["LAB_CONTROL_TOKEN_FILE"] == "/control/token"
    assert "control:/control:ro" in target["volumes"]


def test_keys_are_not_build_or_environment_requirements():
    data = (ROOT / "docker-compose.yml").read_text()
    assert "API_KEY" not in data
    assert "${TUMULT_MCP_TOKEN" not in data
    assert "latest" not in data


def test_build_installs_checksum_pinned_real_tumult():
    dockerfile = (ROOT / "agent/Dockerfile").read_text()
    assert "install_tumult.py" in dockerfile
    installer = (ROOT / "scripts/install_tumult.py").read_text()
    assert "extractall" not in installer
    spec = importlib.util.spec_from_file_location(
        "install_tumult", ROOT / "scripts/install_tumult.py"
    )
    pinned = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(pinned)
    version = pinned.VERSION
    assert re.fullmatch(r"\d+\.\d+\.\d+", version)
    # One release, one checksum per supported architecture.
    assert set(pinned.ASSETS) == {"x86_64", "aarch64"}
    checksums = [checksum for _, checksum in pinned.ASSETS.values()]
    assert all(re.fullmatch(r"[0-9a-f]{64}", checksum) for checksum in checksums)
    assert len(set(checksums)) == len(checksums)
    # The local check script asks for a binary of the same release.
    assert f"Tumult {version} " in (ROOT / "scripts/check.sh").read_text()
