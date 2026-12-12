"""The control program of the lab Postgres pair, driven with a fake postmaster."""

import contextlib
import importlib.util
import json
import os
import signal
import stat
import sys
import threading
import time
from collections.abc import Callable, Iterator
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import pytest

ROOT = Path(__file__).parents[1]
FAKE = Path(__file__).with_name("fake_pg.py")
TOKEN = "a-control-token-for-the-tests"

spec = importlib.util.spec_from_file_location(
    "lab_pgctl", ROOT / "targets/postgres/pgctl.py"
)
module = importlib.util.module_from_spec(spec)
# A dataclass looks its module up by name.
sys.modules[spec.name] = module
spec.loader.exec_module(module)


def alive(pid: int) -> bool:
    """A process that is gone or a zombie is not alive."""
    try:
        text = Path(f"/proc/{pid}/stat").read_text()
    except (FileNotFoundError, ProcessLookupError):
        # ProcessLookupError: the process went while its file was read.
        return False
    return text.rsplit(")", 1)[1].split()[0] != "Z"


def wait_until(predicate: Callable[[], bool], timeout: float = 5.0) -> None:
    deadline = time.monotonic() + timeout
    while not predicate():
        assert time.monotonic() < deadline, "the condition did not come true"
        time.sleep(0.02)


def children(pgdata: Path) -> list[int]:
    return [int(pid) for pid in (pgdata / "children").read_text().split()]


def reloads(pgdata: Path) -> int:
    path = pgdata / "reloads"
    return len(path.read_text().splitlines()) if path.exists() else 0


@pytest.fixture
def lab(tmp_path: Path) -> Iterator[Callable[..., object]]:
    made = []

    def make(
        role: str = "primary",
        *,
        server_args: tuple[str, ...] = (),
        copy_failures: int = 0,
        copy_args: tuple[str, ...] = (),
        copy_timeout_s: float = 5.0,
        start_timeout_s: float = 5.0,
        password: str = "replication-secret",
    ) -> object:
        base = tmp_path / f"{role}-{len(made)}"
        pgdata = base / "data"
        runtime = base / "run"
        pgdata.mkdir(parents=True)
        runtime.mkdir()
        settings = module.Settings(
            role=role,
            pgdata=pgdata,
            runtime_dir=runtime,
            server_command=(sys.executable, str(FAKE), "serve", str(pgdata))
            + server_args,
            copy_command=(
                sys.executable,
                str(FAKE),
                "copy",
                str(pgdata),
                str(base / "copies"),
                str(copy_failures),
            )
            + copy_args,
            primary_host="pg-primary",
            replication_password=password,
            start_timeout_s=start_timeout_s,
            copy_timeout_s=copy_timeout_s,
            copy_retry_s=0.05,
            stop_grace_s=1.0,
            poll_s=0.02,
        )
        supervisor = module.Supervisor(settings)
        made.append(supervisor)
        return supervisor

    yield make
    for supervisor in made:
        supervisor.shutdown()
        with contextlib.suppress(FileNotFoundError):
            for pid in children(supervisor.settings.pgdata):
                with contextlib.suppress(ProcessLookupError):
                    os.kill(pid, signal.SIGKILL)


@contextlib.contextmanager
def serving(supervisor: object) -> Iterator[str]:
    server = module.make_server("127.0.0.1", 0, TOKEN, supervisor)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}"
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def call(
    base: str,
    method: str,
    path: str,
    body: object = None,
    *,
    token: str | None = TOKEN,
    raw: bytes | None = None,
) -> tuple[int, dict]:
    data = raw if raw is not None else None
    if body is not None:
        data = json.dumps(body).encode()
    headers = {"Authorization": f"Bearer {token}"} if token is not None else {}
    request = Request(base + path, data=data, method=method, headers=headers)
    try:
        with urlopen(request, timeout=10) as response:
            return response.status, json.loads(response.read())
    except HTTPError as error:
        return error.code, json.loads(error.read())


def test_start_waits_until_the_postmaster_says_ready_and_takes_writes(lab):
    primary = lab("primary")
    result = primary.start()
    pid_file = (primary.settings.pgdata / "postmaster.pid").read_text()
    assert result["changed"] is True
    assert result["state"] == "running"
    assert result["takes_writes"] is True
    assert result["replication"] is None
    assert result["pid"] == int(pid_file.split()[0])


def test_start_does_not_trust_a_pid_file_of_another_server(lab):
    primary = lab("primary", server_args=("--foreign-pid-for", "0.5"))
    began = time.monotonic()
    primary.start()
    assert time.monotonic() - began >= 0.5
    assert primary.status()["state"] == "running"


def test_fast_stop_ends_the_server_with_sigint_and_waits_for_it(lab):
    primary = lab("primary")
    primary.start()
    backends = children(primary.settings.pgdata)
    result = primary.stop("fast", 5)
    assert result["changed"] is True
    assert result["escalated"] is False
    assert result["state"] == "stopped"
    assert result["pid"] is None
    # The fake removes its pid file only on SIGINT, as a fast shutdown does.
    assert not (primary.settings.pgdata / "postmaster.pid").exists()
    assert not any(alive(pid) for pid in backends)


def test_kill_ends_the_postmaster_and_every_child_like_a_crash(lab):
    primary = lab("primary")
    primary.start()
    postmaster = primary.status()["pid"]
    backends = children(primary.settings.pgdata)
    result = primary.stop("kill")
    assert result["changed"] is True
    assert result["state"] == "stopped"
    # A crash leaves the pid file behind; a fast shutdown removes it.
    assert (primary.settings.pgdata / "postmaster.pid").exists()
    assert not alive(postmaster)
    wait_until(lambda: not any(alive(pid) for pid in backends))


def test_a_fast_stop_that_runs_out_of_time_becomes_a_kill(lab):
    primary = lab("primary", server_args=("--ignore-int",))
    primary.start()
    backends = children(primary.settings.pgdata)
    result = primary.stop("fast", 1)
    assert result["escalated"] is True
    assert result["state"] == "stopped"
    wait_until(lambda: not any(alive(pid) for pid in backends))


def test_stop_and_start_a_second_time_change_nothing(lab):
    primary = lab("primary")
    assert primary.start()["changed"] is True
    assert primary.start()["changed"] is False
    assert primary.stop("fast", 5)["changed"] is True
    assert primary.stop("fast", 5)["changed"] is False
    assert primary.stop("kill")["changed"] is False
    assert primary.status()["state"] == "stopped"


def test_a_server_that_exits_on_its_own_shows_as_stopped_with_the_reason(lab):
    primary = lab("primary", server_args=("--exit-after", "0.4", "--exit-code", "7"))
    primary.start()
    wait_until(lambda: primary.status()["state"] == "stopped")
    status = primary.status()
    assert status["pid"] is None
    assert "code 7" in status["last_error"]


def test_start_reports_a_server_that_exits_while_it_starts(lab):
    primary = lab("primary", server_args=("--exit-after", "0", "--exit-code", "4"))
    with pytest.raises(module.Failed, match="code 4"):
        primary.start()
    assert primary.status()["state"] == "stopped"
    assert "code 4" in primary.status()["last_error"]


def test_start_gives_up_on_a_server_that_is_never_ready_and_kills_it(lab):
    primary = lab("primary", server_args=("--ready-after", "60"), start_timeout_s=0.5)
    with pytest.raises(module.Failed, match="not ready"):
        primary.start()
    backends = children(primary.settings.pgdata)
    assert primary.status()["state"] == "stopped"
    wait_until(lambda: not any(alive(pid) for pid in backends))


def test_reset_copies_the_primary_and_starts_a_streaming_standby(lab):
    standby = lab("standby")
    result = standby.reset()
    pgdata = standby.settings.pgdata
    assert result["changed"] is True
    assert result["state"] == "running"
    assert result["takes_writes"] is False
    assert result["replication"] == "streaming"
    assert (pgdata / "standby.signal").exists()
    included = "include_if_exists = 'lab-replication.conf'"
    assert included in (pgdata / "postgresql.conf").read_text().splitlines()
    conninfo = standby.settings.conninfo
    assert (pgdata / "lab-replication.conf").read_text() == (
        f"primary_conninfo = '{conninfo}'\n"
    )


def test_the_standby_reads_its_password_from_a_file_not_from_its_settings(lab):
    standby = lab("standby", password="pa:ss\\word")
    passfile = standby.settings.runtime_dir / "lab-replication.pgpass"
    assert passfile.read_text() == "*:*:*:*:pa\\:ss\\\\word\n"
    assert stat.S_IMODE(passfile.stat().st_mode) == 0o600
    assert "pa:ss" not in standby.settings.conninfo
    assert f"passfile={passfile}" in standby.settings.conninfo


def test_reset_tries_the_copy_again_until_the_primary_answers(lab):
    standby = lab("standby", copy_failures=2)
    standby.reset()
    copies = standby.settings.pgdata.parent / "copies"
    assert copies.read_text() == "3"
    assert standby.status()["state"] == "running"


def test_reset_reports_a_copy_that_never_works_and_leaves_the_standby_stopped(lab):
    standby = lab("standby", copy_failures=1000, copy_timeout_s=0.5)
    with pytest.raises(module.Failed, match="could not connect to the primary"):
        standby.reset()
    status = standby.status()
    assert status["state"] == "stopped"
    assert "could not connect to the primary" in status["last_error"]


def test_reset_ends_a_copy_that_hangs_when_the_time_is_up(lab):
    standby = lab("standby", copy_args=("--hang",), copy_timeout_s=0.5)
    began = time.monotonic()
    with pytest.raises(module.Failed, match="took longer than 0.5 s"):
        standby.reset()
    assert time.monotonic() - began < 5
    assert standby.status()["state"] == "stopped"


def test_a_copy_cut_off_by_the_deadline_keeps_the_error_before_it(lab):
    standby = lab("standby", copy_failures=1, copy_args=("--hang",), copy_timeout_s=1.0)
    with pytest.raises(module.Failed, match="could not connect to the primary"):
        standby.reset()
    assert (standby.settings.pgdata.parent / "copies").read_text() == "2"


def test_reset_wipes_a_promoted_standby_before_it_copies(lab):
    standby = lab("standby")
    standby.reset()
    pgdata = standby.settings.pgdata
    # A promoted server removes standby.signal and then takes writes.
    (pgdata / "standby.signal").unlink()
    wait_until(lambda: standby.status()["takes_writes"] is True)
    assert standby.status()["replication"] is None
    (pgdata / "base" / "after-the-promote").mkdir(parents=True)
    (pgdata / "written-after-the-promote").write_text("row")
    result = standby.reset()
    assert not (pgdata / "written-after-the-promote").exists()
    assert not (pgdata / "base").exists()
    assert result["replication"] == "streaming"
    assert result["takes_writes"] is False


def test_pause_and_resume_rewrite_the_replication_settings_and_reload(lab):
    standby = lab("standby")
    standby.reset()
    pgdata = standby.settings.pgdata
    settings_file = pgdata / "lab-replication.conf"
    streaming = settings_file.read_text()

    paused = standby.pause()
    assert paused["changed"] is True
    assert paused["replication"] == "paused"
    assert settings_file.read_text() == "primary_conninfo = ''\n"
    wait_until(lambda: reloads(pgdata) == 1)
    assert standby.pause()["changed"] is False

    resumed = standby.resume()
    assert resumed["changed"] is True
    assert resumed["replication"] == "streaming"
    assert settings_file.read_text() == streaming
    wait_until(lambda: reloads(pgdata) == 2)
    assert standby.resume()["changed"] is False
    time.sleep(0.2)
    assert reloads(pgdata) == 2


def test_calls_that_do_not_fit_the_role_or_the_state_are_refused(lab):
    primary = lab("primary")
    primary.start()
    for refused in (primary.reset, primary.pause, primary.resume):
        with pytest.raises(module.Refused, match="only the standby"):
            refused()
    standby = lab("standby")
    with pytest.raises(module.Refused, match="no copy of the primary"):
        standby.start()
    with pytest.raises(module.Refused, match="not running"):
        standby.pause()
    standby.reset()
    standby.stop("fast", 5)
    with pytest.raises(module.Refused, match="not running"):
        standby.resume()


def test_pause_is_refused_once_the_standby_was_promoted(lab):
    standby = lab("standby")
    standby.reset()
    (standby.settings.pgdata / "standby.signal").unlink()
    with pytest.raises(module.Refused, match="promoted"):
        standby.pause()


def test_a_call_while_another_runs_is_refused_as_busy(lab):
    primary = lab("primary", server_args=("--ready-after", "1.0"))
    starting = threading.Thread(target=primary.start)
    starting.start()
    wait_until(lambda: primary.status()["state"] == "starting")
    assert primary.status()["busy"] == "start"
    with pytest.raises(module.Refused, match="busy"):
        primary.stop("kill")
    starting.join()
    assert primary.status()["state"] == "running"
    assert primary.status()["busy"] is None


def test_boot_starts_the_primary_and_copies_only_an_empty_standby(lab):
    primary = lab("primary")
    primary.boot()
    assert primary.status()["state"] == "running"
    standby = lab("standby")
    standby.boot()
    copies = standby.settings.pgdata.parent / "copies"
    assert standby.status()["replication"] == "streaming"
    assert copies.read_text() == "1"
    standby.stop("fast", 5)
    standby.boot()
    assert standby.status()["state"] == "running"
    assert copies.read_text() == "1"


def test_a_failed_boot_is_kept_in_the_status(lab):
    standby = lab("standby", copy_failures=1000, copy_timeout_s=0.5)
    standby.boot()
    status = standby.status()
    assert status["state"] == "stopped"
    assert "could not connect to the primary" in status["last_error"]


def test_shutdown_stops_the_server_fast(lab):
    primary = lab("primary")
    primary.start()
    primary.shutdown()
    assert primary.status()["state"] == "stopped"
    assert not (primary.settings.pgdata / "postmaster.pid").exists()


def test_settings_from_the_environment_build_the_standby_copy(tmp_path):
    secret = tmp_path / "replication-password"
    secret.write_text("from-a-file\n")
    env = {
        "LAB_PG_ROLE": "standby",
        "PGDATA": str(tmp_path / "data"),
        "LAB_PG_RUNTIME_DIR": str(tmp_path / "run"),
        "LAB_PG_PRIMARY_HOST": "pg-primary",
        "LAB_PG_REPLICATION_PASSWORD_FILE": str(secret),
    }
    settings = module.Settings.from_env(env)
    assert settings.role == "standby"
    assert settings.server_command == module.SERVER_COMMAND
    assert settings.replication_password == "from-a-file"
    assert settings.conninfo == (
        f"host=pg-primary port=5432 user=replicator "
        f"passfile={tmp_path / 'run' / 'lab-replication.pgpass'}"
    )
    assert settings.copy_command == (
        "pg_basebackup",
        f"--dbname={settings.conninfo}",
        f"--pgdata={tmp_path / 'data'}",
        "--wal-method=stream",
        "--checkpoint=fast",
        "--no-password",
    )
    primary = module.Settings.from_env({"LAB_PG_ROLE": "primary"})
    assert primary.pgdata == Path("/var/lib/postgresql/data/pgdata")
    assert primary.copy_command == ()


@pytest.mark.parametrize(
    "change",
    [
        {"LAB_PG_ROLE": "leader"},
        {"LAB_PG_PRIMARY_HOST": "pg primary"},
        {"LAB_PG_PRIMARY_HOST": "pg-primary' port=1"},
        {"LAB_PG_PRIMARY_PORT": "99999"},
        {"LAB_PG_REPLICATION_USER": "Bad-User"},
        {"LAB_PG_RUNTIME_DIR": "/var/run/post gresql"},
        {"PGDATA": "/"},
        {"LAB_PG_REPLICATION_PASSWORD": ""},
        {"LAB_START_TIMEOUT_S": "0"},
    ],
)
def test_settings_refuse_values_that_could_break_the_server_settings(change):
    env = {
        "LAB_PG_ROLE": "standby",
        "LAB_PG_PRIMARY_HOST": "pg-primary",
        "LAB_PG_REPLICATION_PASSWORD": "a-password",
    }
    with pytest.raises(ValueError):
        module.Settings.from_env(env | change)


def test_the_control_token_must_be_long_and_may_come_from_a_file(tmp_path):
    with pytest.raises(ValueError, match="16 characters"):
        module.read_token({"LAB_CONTROL_TOKEN": "short"})
    token_file = tmp_path / "token"
    token_file.write_text(TOKEN + "\n")
    assert module.read_token({"LAB_CONTROL_TOKEN_FILE": str(token_file)}) == TOKEN


def test_every_call_needs_the_control_token(lab):
    primary = lab("primary")
    with serving(primary) as base:
        for method, path in (
            ("GET", "/status"),
            ("POST", "/stop"),
            ("POST", "/start"),
            ("POST", "/nowhere"),
        ):
            for token in (None, "not-the-token", "é-not-ascii-at-all"):
                status, body = call(base, method, path, {}, token=token)
                assert status == 401
                assert body == {"error": "control authentication required"}
        status, body = call(base, "GET", "/status")
        assert status == 200
        assert body["role"] == "primary"
        assert body["state"] == "stopped"


def test_http_stop_and_start_drive_the_server(lab):
    primary = lab("primary")
    primary.start()
    with serving(primary) as base:
        status, body = call(base, "POST", "/stop", {"mode": "kill"})
        assert (status, body["state"], body["changed"]) == (200, "stopped", True)
        status, body = call(base, "POST", "/start")
        assert (status, body["state"], body["changed"]) == (200, "running", True)
        status, body = call(base, "POST", "/start", {})
        assert (status, body["changed"]) == (200, False)
        status, body = call(base, "POST", "/stop", {"mode": "fast", "timeout_s": 5})
        assert (status, body["state"], body["escalated"]) == (200, "stopped", False)


@pytest.mark.parametrize(
    "method,path,body,raw,code",
    [
        ("POST", "/pause", {}, None, 409),
        ("POST", "/stop", {"mode": "nuke"}, None, 400),
        ("POST", "/stop", {"mode": "fast", "timeout_s": True}, None, 400),
        ("POST", "/stop", {"mode": "fast", "timeout_s": 61}, None, 400),
        ("POST", "/stop", {"mode": "fast", "extra": 1}, None, 400),
        ("POST", "/stop", None, None, 400),
        ("POST", "/start", {"extra": 1}, None, 400),
        ("POST", "/start", None, b"[]", 400),
        ("POST", "/start", None, b"{not json", 400),
        ("POST", "/start", None, b"{}" + b" " * 2000, 400),
        ("GET", "/stop", None, None, 405),
        ("GET", "/nowhere", None, None, 404),
        ("POST", "/nowhere", {}, None, 404),
    ],
)
def test_http_answers_refusals_and_bad_requests_with_their_own_codes(
    lab, method, path, body, raw, code
):
    primary = lab("primary")
    primary.start()
    with serving(primary) as base:
        status, answer = call(base, method, path, body, raw=raw)
    assert status == code
    assert answer["error"]
    assert primary.status()["state"] == "running"


def test_http_reports_a_failed_operation_as_a_server_error(lab):
    primary = lab("primary", server_args=("--exit-after", "0", "--exit-code", "5"))
    with serving(primary) as base:
        status, body = call(base, "POST", "/start")
    assert status == 500
    assert "code 5" in body["error"]
    assert body["state"] == "stopped"


def test_check_passes_only_while_the_server_runs(lab, monkeypatch):
    primary = lab("primary")
    primary.start()
    with serving(primary) as base:
        monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
        monkeypatch.setenv("LAB_CONTROL_PORT", base.rsplit(":", 1)[1])
        assert module.main(["check"]) == 0
        primary.stop("kill")
        assert module.main(["check"]) == 1
    assert module.main(["check"]) == 1


def test_call_prints_the_answer_and_fails_on_a_refusal(lab, monkeypatch, capsys):
    primary = lab("primary")
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    with serving(primary) as base:
        assert module.main(["call", "--url", base, "GET", "/status"]) == 0
        assert json.loads(capsys.readouterr().out)["role"] == "primary"
        assert module.main(["call", "--url", base, "POST", "/pause", "{}"]) == 1
        assert "only the standby" in capsys.readouterr().out
