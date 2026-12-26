"""The program the DR lab runs itself after a run and in the drill by hand:
restore a database the run lost, and restore a backup into a check
database. Tumult runs none of it: the lessons use the tools of Tumult.

Each test runs the real program against a stand-in psql and a stand-in
restore of the Postgres plugin."""

import json
import os
import subprocess
import sys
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
        "LAB_PLUGINS_DIR": str(tmp_path / "plugins"),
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
    assert "restore-if-lost" in done.stderr and "restore-check" in done.stderr
    assert "health" not in done.stderr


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


def test_the_restore_is_in_the_plugins_of_the_image_when_no_folder_is_named(
    monkeypatch,
):
    monkeypatch.delenv("LAB_PLUGINS_DIR", raising=False)

    assert (
        dr_activity.restore_script()
        == Path("/opt/tumult/plugins") / dr_activity.RESTORE
    )


def test_the_restore_is_in_the_first_folder_the_lab_names(monkeypatch, tmp_path):
    monkeypatch.setenv("LAB_PLUGINS_DIR", f"{tmp_path}:/elsewhere")

    assert dr_activity.restore_script() == tmp_path / dr_activity.RESTORE
