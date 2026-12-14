"""dr-setup makes the passwords of the DR pair once, for user 10001 alone."""

import importlib.util
import re
import stat
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).parents[1]

spec = importlib.util.spec_from_file_location("lab_dr_setup", ROOT / "setup.py")
setup = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = setup
spec.loader.exec_module(setup)

NAMES = ["app-password", "postgres-password", "replication-password"]


@pytest.fixture
def owners(monkeypatch):
    """The owner each path got, as a test that runs as root would see it."""
    given: dict[str, tuple[int, int]] = {}
    monkeypatch.setattr(
        setup.os, "chown", lambda path, uid, gid: given.update({str(path): (uid, gid)})
    )
    return given


def test_a_first_start_makes_each_password_for_the_lab_user_alone(tmp_path, owners):
    made = setup.make_secrets(tmp_path)
    assert sorted(made) == NAMES
    assert sorted(path.name for path in tmp_path.iterdir()) == NAMES
    for name in NAMES:
        path = tmp_path / name
        assert re.fullmatch(r"[A-Za-z0-9_-]{32}", path.read_text())
        assert stat.S_IMODE(path.stat().st_mode) == 0o400
        assert owners[str(path)] == (10001, 10001)
    assert len({(tmp_path / name).read_text() for name in NAMES}) == 3
    # The lab user may enter the folder; no other user may.
    assert stat.S_IMODE(tmp_path.stat().st_mode) == 0o750
    assert owners[str(tmp_path)] == (0, 10001)


def test_a_second_start_keeps_the_passwords_the_pair_has(tmp_path, owners):
    setup.make_secrets(tmp_path)
    before = {name: (tmp_path / name).read_text() for name in NAMES}
    assert setup.make_secrets(tmp_path) == []
    assert {name: (tmp_path / name).read_text() for name in NAMES} == before


def test_an_empty_password_of_a_broken_start_is_made_again(tmp_path, owners):
    setup.make_secrets(tmp_path)
    kept = (tmp_path / "app-password").read_text()
    broken = tmp_path / "postgres-password"
    broken.chmod(0o600)
    broken.write_text("")
    assert setup.make_secrets(tmp_path) == ["postgres-password"]
    assert len(broken.read_text()) == 32
    assert (tmp_path / "app-password").read_text() == kept


def test_the_setup_writes_to_the_folder_compose_mounts(tmp_path, owners, monkeypatch):
    monkeypatch.setenv("DR_SECRETS_DIR", str(tmp_path))
    assert setup.main() == 0
    assert sorted(path.name for path in tmp_path.iterdir()) == NAMES
    monkeypatch.delenv("DR_SECRETS_DIR")
    assert setup.SECRETS_DIR == Path("/secrets")
