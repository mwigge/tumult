"""The steps the DR lessons run with Python: read the orders app, wait until
it lost its database or until it writes to a server again, and the
rollback that restores a lost database.

Each test runs the real program as Tumult runs it, against a stub orders
app on a loopback port, a stand-in psql and a stand-in restore of the
Postgres plugin. The steps that stop and pause a server of the pair are in
test_switch_pair."""

import json
import os
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

from drlab import dr_activity

HELPER = Path(__file__).resolve().parents[1] / "drlab" / "dr_activity.py"
# A psql that answers as FAKE_PSQL says: t (the table is there), f (it is
# not), fail (no database) or down (no server). It writes down its arguments.
FAKE_PSQL = """#!/bin/sh
echo "$*" >> "$FAKE_LOG"
case "$FAKE_PSQL" in
    fail) echo 'psql: error: database "orders" does not exist' >&2; exit 2 ;;
    down) echo 'psql: error: connection to server failed: Connection refused' >&2; exit 2 ;;
    *) echo "$FAKE_PSQL" ;;
esac
"""
# The restore of the Postgres plugin: it writes down what it was given.
FAKE_RESTORE = """#!/bin/sh
echo "restore $TUMULT_PG_HOST $TUMULT_PG_USER $TUMULT_PG_DATABASE $TUMULT_BACKUP_PATH $TUMULT_PG_PASSWORD" >> "$FAKE_LOG"
[ "$FAKE_RESTORE" = fail ] && { echo "pg_restore: error: bad archive" >&2; exit 1; }
echo '{"database":"orders","finished_at":1}'
"""


class Orders:
    """The orders app as /health answers: the statuses to give, in turn, and
    the server it writes to while it takes orders."""

    def __init__(self) -> None:
        self.statuses = [200]
        self.asked = 0
        self.writes_to = "lab-pg-primary:5432"
        app = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                status = app.statuses[min(app.asked, len(app.statuses) - 1)]
                app.asked += 1
                body = json.dumps(
                    {
                        "status": "ok" if status == 200 else "down",
                        "server": app.writes_to if status == 200 else None,
                    }
                )
                self.send_response(status)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body.encode())

            def log_message(self, *args) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


@pytest.fixture
def orders():
    app = Orders()
    yield app
    app.close()


@pytest.fixture
def tools(tmp_path):
    """A folder with the stand-in psql, a plugin folder with the stand-in
    restore, and the environment a run gives the program."""
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    (bin_dir / "psql").write_text(FAKE_PSQL)
    (bin_dir / "psql").chmod(0o755)
    actions = tmp_path / "plugins" / "tumult-db-postgres" / "actions"
    actions.mkdir(parents=True)
    (actions / "restore.sh").write_text(FAKE_RESTORE)
    backup = tmp_path / "orders.dump"
    backup.write_text("PGDMP")
    env = {
        "PATH": f"{bin_dir}:{os.defpath}",
        "TUMULT_PLUGIN_PATH": str(tmp_path / "plugins"),
        "TUMULT_PG_PASSWORD": "superuser-password-of-the-test",
        "PGPASSWORD": "superuser-password-of-the-test",
        "FAKE_LOG": str(tmp_path / "log"),
        "FAKE_PSQL": "t",
    }
    return {"env": env, "backup": backup, "log": tmp_path / "log"}


def helper(*args: str, env: dict | None = None) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(HELPER), *args],
        env=env or {"PATH": os.defpath},
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )


def test_health_prints_the_status_of_the_orders_app(orders):
    assert helper("health", orders.url).stdout == "200\n"
    orders.statuses = [503]
    done = helper("health", orders.url)
    assert (done.returncode, done.stdout) == (0, "503\n")


def test_health_prints_0_when_nothing_answers():
    done = helper("health", "http://127.0.0.1:1")
    assert (done.returncode, done.stdout) == (0, "0\n")


def test_wait_down_says_lost_once_the_orders_app_stops_taking_orders(orders):
    orders.statuses = [200, 200, 503]
    done = helper("wait-down", orders.url, "10")
    assert (done.returncode, done.stdout) == (0, "lost\n")
    assert orders.asked == 3


def test_wait_down_says_still_up_when_the_time_is_over(orders):
    done = helper("wait-down", orders.url, "1")
    assert (done.returncode, done.stdout) == (0, "still-up\n")


def test_writes_to_waits_for_the_orders_app_and_prints_the_server_it_writes_to(
    orders,
):
    # The app takes no orders until the standby is promoted, then writes to it.
    orders.statuses = [503, 503, 200]
    orders.writes_to = "lab-pg-standby:5432"
    done = helper("writes-to", orders.url, "10")
    assert (done.returncode, done.stdout) == (0, "lab-pg-standby:5432\n")
    assert orders.asked == 3


# The same program, called in this process, so the coverage of the lab counts it.
@pytest.mark.parametrize(
    "statuses,down,printed",
    [
        ([503, 200], False, "lab-pg-standby:5432\n"),
        ([503], False, "none\n"),
        ([200], True, "none\n"),
    ],
)
def test_writes_to_prints_the_server_in_time_or_none(
    orders, capsys, statuses, down, printed
):
    orders.statuses = statuses
    orders.writes_to = "lab-pg-standby:5432"
    url = "http://127.0.0.1:1" if down else orders.url
    assert dr_activity.main(["writes-to", url, "1"]) == 0
    assert capsys.readouterr().out == printed


def test_a_kept_database_is_not_restored(tools):
    done = helper(
        "restore-if-lost",
        "lab-pg-primary",
        "orders",
        str(tools["backup"]),
        env=tools["env"],
    )
    assert done.returncode == 0, done.stderr
    assert json.loads(done.stdout) == {"restored": False, "database": "orders"}
    assert tools["log"].read_text() == (
        "-h lab-pg-primary -U postgres -w -d orders -t -A -c "
        "SELECT to_regclass('public.orders') IS NOT NULL\n"
    )


@pytest.mark.parametrize("answer", ["fail", "f"])
def test_a_lost_database_is_restored_from_the_backup(tools, answer):
    tools["env"]["FAKE_PSQL"] = answer
    done = helper(
        "restore-if-lost",
        "lab-pg-primary",
        "orders",
        str(tools["backup"]),
        env=tools["env"],
    )
    assert done.returncode == 0, done.stderr
    assert json.loads(done.stdout) == {
        "restored": True,
        "database": "orders",
        "backup": str(tools["backup"]),
    }
    restore = tools["log"].read_text().splitlines()[-1]
    assert restore == (
        f"restore lab-pg-primary postgres orders {tools['backup']} "
        "superuser-password-of-the-test"
    )


def test_a_restore_that_fails_fails_the_rollback_with_its_error(tools):
    tools["env"].update(FAKE_PSQL="fail", FAKE_RESTORE="fail")
    done = helper(
        "restore-if-lost",
        "lab-pg-primary",
        "orders",
        str(tools["backup"]),
        env=tools["env"],
    )
    assert done.returncode == 1
    assert "pg_restore: error: bad archive" in done.stderr


def test_a_lost_database_with_no_backup_says_how_to_start_again(tools):
    tools["env"]["FAKE_PSQL"] = "fail"
    tools["backup"].unlink()
    done = helper(
        "restore-if-lost",
        "lab-pg-primary",
        "orders",
        str(tools["backup"]),
        env=tools["env"],
    )
    assert done.returncode == 1
    assert done.stderr.strip() == (
        f"The database orders is lost and there is no backup at "
        f"{tools['backup']}. Start the DR lab again: make lab-reset LAB=dr."
    )
    assert "restore " not in tools["log"].read_text()


def test_a_server_that_does_not_answer_is_not_taken_for_a_lost_database(tools):
    tools["env"]["FAKE_PSQL"] = "down"
    done = helper(
        "restore-if-lost",
        "lab-pg-primary",
        "orders",
        str(tools["backup"]),
        env=tools["env"],
    )
    assert done.returncode == 1
    assert done.stderr.strip() == (
        "The lab cannot reach lab-pg-primary to check the database orders: "
        "psql: error: connection to server failed: Connection refused"
    )
    assert "restore " not in tools["log"].read_text()


def test_the_program_names_its_commands_when_it_gets_another():
    done = helper("drop-everything")
    assert done.returncode == 2
    assert "health" in done.stderr and "restore-if-lost" in done.stderr


# The drill by hand of lesson 6: the backup goes into a check database, and
# the lab counts what it holds. The orders database stays as it is.
COUNTED = "1234|2026-12-14T10:12:31Z"


@pytest.fixture
def drill_tools(tools, monkeypatch):
    """The stand-ins of `tools` in the environment of this process, so the
    coverage of the lab counts the program; psql answers the count."""
    for key, value in tools["env"].items():
        monkeypatch.setenv(key, value)
    monkeypatch.setenv("FAKE_PSQL", COUNTED)
    return tools


def test_restore_check_restores_the_backup_into_the_check_database_and_counts_it(
    drill_tools, capsys
):
    backup = str(drill_tools["backup"])
    assert (
        dr_activity.main(["restore-check", "lab-pg-primary", "orders_check", backup])
        == 0
    )
    done = json.loads(capsys.readouterr().out)
    assert done["database"] == "orders_check"
    assert done["backup"] == backup
    assert done["check"]["orders"] == 1234
    assert done["check"]["newest_order_at"] == "2026-12-14T10:12:31Z"
    # The times of the lab clock, in order: the restore, then the count.
    times = [
        done["restore"]["started_at_ns"],
        done["restore"]["ended_at_ns"],
        done["check"]["started_at_ns"],
        done["check"]["ended_at_ns"],
    ]
    assert times == sorted(times) and times[0] > 1_700_000_000 * 10**9
    restore, count = drill_tools["log"].read_text().splitlines()
    assert restore == (
        f"restore lab-pg-primary postgres orders_check {backup} "
        "superuser-password-of-the-test"
    )
    assert count.startswith("-h lab-pg-primary -U postgres -w -d orders_check -t -A")
    assert "count(*)" in count and "max(written_at)" in count


def test_restore_check_never_restores_into_the_orders_database(drill_tools, capsys):
    backup = str(drill_tools["backup"])
    for database in ("orders", "Orders; DROP", ""):
        assert (
            dr_activity.main(["restore-check", "lab-pg-primary", database, backup]) == 2
        )
    said = capsys.readouterr().err
    assert "The drill restores into a check database, never into orders." in said
    assert not drill_tools["log"].exists()


def test_restore_check_with_no_backup_says_which_lesson_makes_it(drill_tools, capsys):
    drill_tools["backup"].unlink()
    backup = str(drill_tools["backup"])
    # Its own code: the lab says this as it is, with no hint to reset.
    assert (
        dr_activity.main(["restore-check", "lab-pg-primary", "orders_check", backup])
        == 3
    )
    assert capsys.readouterr().err.strip() == (
        f"There is no backup at {backup}. The lesson Back up and restore "
        "makes it: run that lesson, then do the drill."
    )
    assert not drill_tools["log"].exists()


def test_restore_check_that_cannot_restore_says_what_pg_restore_said(
    drill_tools, monkeypatch, capsys
):
    monkeypatch.setenv("FAKE_RESTORE", "fail")
    backup = str(drill_tools["backup"])
    assert (
        dr_activity.main(["restore-check", "lab-pg-primary", "orders_check", backup])
        == 1
    )
    assert "pg_restore: error: bad archive" in capsys.readouterr().err
    assert "-d orders_check" not in drill_tools["log"].read_text()


@pytest.mark.parametrize(
    "answer,why",
    [
        ("down", "connection to server failed"),
        ("many|rows", "psql said 'many|rows'"),
    ],
)
def test_restore_check_that_cannot_count_the_orders_says_why(
    drill_tools, monkeypatch, capsys, answer, why
):
    monkeypatch.setenv("FAKE_PSQL", answer)
    backup = str(drill_tools["backup"])
    assert (
        dr_activity.main(["restore-check", "lab-pg-primary", "orders_check", backup])
        == 1
    )
    said = capsys.readouterr().err
    assert said.startswith(
        "The backup is restored into orders_check, but the lab cannot count "
        "its orders: "
    )
    assert why in said


def test_restore_check_runs_as_its_own_program(tools):
    tools["env"]["FAKE_PSQL"] = "0|"
    done = helper(
        "restore-check",
        "lab-pg-primary",
        "orders_check",
        str(tools["backup"]),
        env=tools["env"],
    )
    assert done.returncode == 0, done.stderr
    check = json.loads(done.stdout)["check"]
    # An empty backup holds no order, so it has no newest one.
    assert (check["orders"], check["newest_order_at"]) == (0, None)


def test_the_restore_is_in_the_plugins_of_the_image_when_no_folder_is_named(monkeypatch):
    monkeypatch.delenv("TUMULT_PLUGIN_PATH", raising=False)

    assert dr_activity.restore_script() == Path("/opt/tumult/plugins") / dr_activity.RESTORE


def test_the_restore_is_in_the_first_folder_the_lab_names(monkeypatch, tmp_path):
    monkeypatch.setenv("TUMULT_PLUGIN_PATH", f"{tmp_path}:/elsewhere")

    assert dr_activity.restore_script() == tmp_path / dr_activity.RESTORE
