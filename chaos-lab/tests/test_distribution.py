"""Runnable container topology must preserve the local sandbox boundary."""

import importlib.util
import re
from pathlib import Path

import yaml

from labkit.testing import hardening_problems, load_compose, published_ports

ROOT = Path(__file__).parents[1]
REPO = ROOT.parent


def compose():
    return load_compose(ROOT / "docker-compose.yml")


def installer():
    spec = importlib.util.spec_from_file_location(
        "install_tumult", ROOT / "scripts/install_tumult.py"
    )
    pinned = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(pinned)
    return pinned


def workspace_version() -> str:
    cargo = (REPO / "Cargo.toml").read_text().split("[workspace.package]", 1)[1]
    return re.search(r'^version = "([^"]+)"', cargo, re.M)[1]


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
    text = (ROOT / "scripts/install_tumult.py").read_text()
    assert "extractall" not in text
    pinned = installer()
    version = pinned.VERSION
    assert re.fullmatch(r"\d+\.\d+\.\d+", version)
    # One release, one checksum per supported architecture.
    assert set(pinned.ASSETS) == {"x86_64", "aarch64"}
    checksums = [checksum for _, checksum in pinned.ASSETS.values()]
    assert all(re.fullmatch(r"[0-9a-f]{64}", checksum) for checksum in checksums)
    assert len(set(checksums)) == len(checksums)
    # The local check script asks for a binary of the same release.
    assert f"Tumult {version} " in (ROOT / "scripts/check.sh").read_text()


def test_the_lab_runs_a_tumult_of_the_major_version_of_this_tree():
    # The lesson experiments use fields of this Tumult, such as `target`,
    # that an older major version refuses.
    pinned = installer().VERSION.split(".")[0]
    assert pinned == workspace_version().split(".")[0]


def test_the_pinned_assets_have_the_names_release_yml_gives_them():
    release = yaml.safe_load((REPO / ".github/workflows/release.yml").read_text())
    build = release["jobs"]["build"]
    targets = {entry["target"] for entry in build["strategy"]["matrix"]["include"]}
    package = next(step for step in build["steps"] if step.get("name") == "Package")
    assert 'ARCHIVE="tumult-${TAG}-${{ matrix.target }}"' in package["run"]
    assert "release/tumult-net-proxyd" in package["run"]
    pinned = installer()
    for architecture, _ in pinned.ASSETS.values():
        target = f"{architecture}-unknown-linux-musl"
        assert target in targets
        assert pinned.asset_name(architecture) == f"tumult-v{pinned.VERSION}-{target}"


def test_both_ways_the_lab_runs_take_one_lesson_package():
    """The standalone image and the labs image copy the same chaos lab folders."""
    alone = (ROOT / "agent/Dockerfile").read_text()
    stack = (REPO / "labs/engine/Dockerfile").read_text()
    for folder in ("agent/", "web/"):
        assert f"COPY {folder} /app/{folder}" in alone
        assert f"COPY --from=chaos {folder} /app/chaos/{folder}" in stack
    assert "COPY agent/requirements.txt " in alone
    assert "COPY --from=chaos agent/requirements.txt " in stack
