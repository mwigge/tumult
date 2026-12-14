"""The steps of the DR lessons that Tumult runs with Python.

The experiments of the DR lab name this program as `${helper}`; the lab
fills in its path for each run. It needs the standard library alone.

    health URL
        Print the HTTP status of URL/health, the orders app: 200 while it
        takes orders, 503 while it does not, 0 when nothing answers.
    wait-down URL SECONDS
        Ask URL/health every half second until it answers 503, then print
        `lost`. Print `still-up` when SECONDS pass first.
    restore-if-lost HOST DATABASE BACKUP
        The rollback of a lesson that loses the database: when DATABASE on
        HOST has no table orders, restore it from BACKUP with the restore
        of the Postgres plugin. A run that a learner stops between the loss
        and the restore so leaves no lost database. Print what it did as
        JSON; exit 1 when the restore fails, or when the server does not
        answer, since then nothing says the database is lost.

psql and the plugin log in as the superuser postgres with the password of
the environment of the run (PGPASSWORD and TUMULT_PG_PASSWORD), which the
lab sets and the experiment never holds. TUMULT_PLUGIN_PATH names the
folder of the plugins.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request
from pathlib import Path
from urllib.error import HTTPError

USER = "postgres"
TABLE_THERE = "SELECT to_regclass('public.orders') IS NOT NULL"
RESTORE = Path("tumult-db-postgres") / "actions" / "restore.sh"
POLL_S = 0.5
TIMEOUT_S = 3
# Calls to the orders app of the lab go straight to it, never to a proxy.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
USAGE = (
    "usage: dr_activity.py health URL | wait-down URL SECONDS | "
    "restore-if-lost HOST DATABASE BACKUP"
)


def status(url: str) -> int:
    """The HTTP status of the health of the orders app; 0 when it does not answer."""
    try:
        # The address is the orders app of the lab, from the experiment.
        with OPENER.open(
            url.rstrip("/") + "/health", timeout=TIMEOUT_S
        ) as answer:  # nosec B310
            return int(answer.status)
    except HTTPError as error:
        return error.code
    except OSError:
        return 0


def wait_down(url: str, seconds: float) -> str:
    """`lost` once the orders app stops taking orders, else `still-up`."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if status(url) == 503:
            return "lost"
        time.sleep(POLL_S)
    return "still-up"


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
    """The restore of the Postgres plugin, in the first folder of plugins."""
    folders = os.environ.get("TUMULT_PLUGIN_PATH", "").split(":")
    return Path(folders[0]) / RESTORE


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
    restored = subprocess.run(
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
    if restored.returncode != 0:
        sys.stderr.write(restored.stderr)
        return 1
    print(json.dumps({"restored": True, "database": database, "backup": str(backup)}))
    return 0


def main(argv: list[str]) -> int:
    match argv:
        case ["health", url]:
            print(status(url))
            return 0
        case ["wait-down", url, seconds]:
            print(wait_down(url, float(seconds)))
            return 0
        case ["restore-if-lost", host, database, backup]:
            return restore_if_lost(host, database, Path(backup))
    print(USAGE, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
