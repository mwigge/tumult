"""What the DR lab runs itself, with Python: never a step of Tumult.

    restore-if-lost HOST DATABASE BACKUP
        After a run that did not complete: when DATABASE on HOST has no
        table orders, restore it from BACKUP with the restore of the
        Postgres plugin. A run that a learner stops between the loss and
        the restore so leaves no lost database. Print what it did as JSON;
        exit 1 when the restore fails, or when the server does not answer,
        since then nothing says the database is lost.
    restore-check HOST DATABASE BACKUP
        The drill by hand of lesson 6: restore BACKUP into DATABASE on
        HOST, a check database such as orders_check, with the restore of
        the Postgres plugin, then count the orders it holds. Print the
        times of the lab clock, the count and the time of the newest order
        as JSON. The drill never restores into the database orders: exit 2
        for it or for a name that is no database name. Exit 3 when there is
        no backup yet, and 1 when the restore or the count fails.

psql and the plugin log in as the superuser postgres with the password of
the environment (PGPASSWORD and TUMULT_PG_PASSWORD), which the lab sets.
The restore script is read from the plugins folder of the image, or from
the first folder in LAB_PLUGINS_DIR when a test names one.
"""

import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

USER = "postgres"
TABLE_THERE = "SELECT to_regclass('public.orders') IS NOT NULL"
# restore-check finds no backup: a lesson makes it, nothing is broken.
NO_BACKUP = 3
# The orders a restored database holds, and the time of the newest, in UTC.
COUNT_ORDERS = (
    "SELECT count(*), coalesce(to_char(max(written_at) AT TIME ZONE 'UTC', "
    "'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), '') FROM orders"
)
LIVE_DATABASE = "orders"
DATABASE_NAME = re.compile(r"[a-z_][a-z0-9_]{0,62}")
RESTORE = Path("tumult-db-postgres") / "actions" / "restore.sh"
# The plugins folder the labs image copies in. Tumult runs its plugins
# from the binary; the lab reads the restore script from this folder.
PLUGINS_OF_THE_IMAGE = "/opt/tumult/plugins"
USAGE = (
    "usage: dr_activity.py restore-if-lost HOST DATABASE BACKUP | "
    "restore-check HOST DATABASE BACKUP"
)


def table_state(host: str, database: str) -> tuple[str, str]:
    """`there` when the table orders is in the database, `lost` when the
    database or its table is gone, else `unknown` with the error of psql."""
    asked = subprocess.run(
        [
            "psql",
            "-h",
            host,
            "-U",
            USER,
            "-w",
            "-d",
            database,
            "-t",
            "-A",
            "-c",
            TABLE_THERE,
        ],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    error = asked.stderr.strip()
    if asked.returncode == 0:
        return ("there" if asked.stdout.strip() == "t" else "lost"), ""
    if "does not exist" in error:
        return "lost", error
    return "unknown", error


def restore_script() -> Path:
    """The restore of the Postgres plugin, in the first folder of plugins the
    lab names, else in the plugins of the image."""
    folders = os.environ.get("LAB_PLUGINS_DIR") or PLUGINS_OF_THE_IMAGE
    return Path(folders.split(":")[0]) / RESTORE


def restore_if_lost(host: str, database: str, backup: Path) -> int:
    state, error = table_state(host, database)
    if state == "there":
        print(json.dumps({"restored": False, "database": database}))
        return 0
    if state == "unknown":
        print(
            f"The lab cannot reach {host} to check the database {database}: {error}",
            file=sys.stderr,
        )
        return 1
    if not backup.is_file():
        print(
            f"The database {database} is lost and there is no backup at {backup}. "
            "Start the DR lab again: make lab-reset LAB=dr.",
            file=sys.stderr,
        )
        return 1
    restored = restore(host, database, backup)
    if restored.returncode != 0:
        sys.stderr.write(restored.stderr)
        return 1
    print(json.dumps({"restored": True, "database": database, "backup": str(backup)}))
    return 0


def restore(host: str, database: str, backup: Path) -> subprocess.CompletedProcess:
    """Restore `backup` into `database` on `host` with the restore of the
    Postgres plugin, which drops the database and makes it again."""
    return subprocess.run(
        ["sh", str(restore_script())],
        env={
            **os.environ,
            "TUMULT_PG_HOST": host,
            "TUMULT_PG_USER": USER,
            "TUMULT_PG_DATABASE": database,
            "TUMULT_BACKUP_PATH": str(backup),
        },
        capture_output=True,
        text=True,
        timeout=300,
        check=False,
    )


def count_orders(host: str, database: str) -> tuple[int, str | None]:
    """The orders `database` holds and the time of the newest; a
    RuntimeError with what psql said when it cannot tell."""
    asked = subprocess.run(
        [
            "psql",
            "-h",
            host,
            "-U",
            USER,
            "-w",
            "-d",
            database,
            "-t",
            "-A",
            "-F",
            "|",
            "-c",
            COUNT_ORDERS,
        ],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    if asked.returncode != 0:
        raise RuntimeError(asked.stderr.strip() or "psql failed")
    count, _, newest = asked.stdout.strip().partition("|")
    if not count.isdigit():
        raise RuntimeError(f"psql said {asked.stdout.strip()!r}")
    return int(count), newest or None


def restore_check(host: str, database: str, backup: Path) -> int:
    """The drill by hand: restore `backup` into the check database
    `database`, count its orders, and print the times as JSON."""
    if database == LIVE_DATABASE or not DATABASE_NAME.fullmatch(database):
        print(
            "The drill restores into a check database, never into orders. "
            f"{database!r} is not one.",
            file=sys.stderr,
        )
        return 2
    if not backup.is_file():
        print(
            f"There is no backup at {backup}. The lesson Back up and restore "
            "makes it: run that lesson, then do the drill.",
            file=sys.stderr,
        )
        return NO_BACKUP
    restore_started = time.time_ns()
    restored = restore(host, database, backup)
    restore_ended = time.time_ns()
    if restored.returncode != 0:
        sys.stderr.write(restored.stderr)
        return 1
    check_started = time.time_ns()
    try:
        orders, newest = count_orders(host, database)
    except RuntimeError as error:
        print(
            f"The backup is restored into {database}, but the lab cannot count "
            f"its orders: {error}",
            file=sys.stderr,
        )
        return 1
    check_ended = time.time_ns()
    print(
        json.dumps(
            {
                "database": database,
                "backup": str(backup),
                "restore": {
                    "started_at_ns": restore_started,
                    "ended_at_ns": restore_ended,
                },
                "check": {
                    "started_at_ns": check_started,
                    "ended_at_ns": check_ended,
                    "orders": orders,
                    "newest_order_at": newest,
                },
            }
        )
    )
    return 0


def main(argv: list[str]) -> int:
    match argv:
        case ["restore-if-lost", host, database, backup]:
            return restore_if_lost(host, database, Path(backup))
        case ["restore-check", host, database, backup]:
            return restore_check(host, database, Path(backup))
    print(USAGE, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
