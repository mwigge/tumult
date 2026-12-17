"""chaos-setup writes the control token of the lab targets once, for user 10001."""

import importlib.util
import re
import stat
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).parents[1]

spec = importlib.util.spec_from_file_location(
    "chaos_lab_setup", ROOT / "scripts" / "setup.py"
)
setup = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = setup
spec.loader.exec_module(setup)


@pytest.fixture
def owners(monkeypatch):
    """The owner each path got, as a test that runs as root would see it."""
    given: dict[str, tuple[int, int]] = {}
    monkeypatch.setattr(
        setup.os, "chown", lambda path, uid, gid: given.update({str(path): (uid, gid)})
    )
    return given


def test_a_first_start_writes_a_token_for_the_lab_user_alone(tmp_path, owners):
    setup.main(tmp_path)
    token = tmp_path / "token"
    assert re.fullmatch(r"[A-Za-z0-9_-]{64}", token.read_text())
    assert stat.S_IMODE(token.stat().st_mode) == 0o600
    assert owners[str(token)] == (10001, 10001)
    assert stat.S_IMODE(tmp_path.stat().st_mode) == 0o750
    assert owners[str(tmp_path)] == (0, 10001)


def test_a_second_start_keeps_the_token_the_targets_have(tmp_path, owners):
    setup.main(tmp_path)
    before = (tmp_path / "token").read_text()
    setup.main(tmp_path)
    assert (tmp_path / "token").read_text() == before


@pytest.mark.parametrize("left", ["", "short-token", "x" * 31])
def test_a_token_a_broken_start_left_too_short_is_written_again(tmp_path, owners, left):
    # The labs refuse a control token of fewer than 32 characters.
    token = tmp_path / "token"
    token.write_text(left)
    setup.main(tmp_path)
    assert len(token.read_text()) == 64
    assert stat.S_IMODE(token.stat().st_mode) == 0o600


def test_a_second_start_keeps_a_token_it_may_not_read(tmp_path, owners):
    # In the stack setup runs as root with no DAC capability, and the token
    # belongs to user 10001 with mode 0600, so setup cannot read it.
    setup.main(tmp_path)
    token = tmp_path / "token"
    before = token.read_text()
    token.chmod(0)
    setup.main(tmp_path)
    assert token.read_text() == before
