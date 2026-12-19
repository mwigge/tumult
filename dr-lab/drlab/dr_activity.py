"""The steps of the DR lessons that Tumult runs with Python.

The experiments of the DR lab name this program as `${helper}`; the lab
fills in its path for each run. It needs the standard library alone.

    health URL
        Print the HTTP status of URL/health, the orders app: 200 while it
        takes orders, 503 while it does not, 0 when nothing answers.
    wait-down URL SECONDS
        Ask URL/health every half second until it answers 503, then print
        `lost`. Print `still-up` when SECONDS pass first.
    writes-to URL SECONDS
        Ask URL/health every half second until the orders app takes
        orders, then print the server it writes to, such as
        lab-pg-standby:5432: the server that takes writes. Print `none`
        when SECONDS pass first.
    restore-if-lost HOST DATABASE BACKUP
        The rollback of a lesson that loses the database: when DATABASE on
        HOST has no table orders, restore it from BACKUP with the restore
        of the Postgres plugin. A run that a learner stops between the loss
        and the restore so leaves no lost database. Print what it did as
        JSON; exit 1 when the restore fails, or when the server does not
        answer, since then nothing says the database is lost.
    restore-check HOST DATABASE BACKUP
        The drill by hand of lesson 6: restore BACKUP into DATABASE on
        HOST, a check database such as orders_check, with the restore of
        the Postgres plugin, then count the orders it holds. Print the
        times of the lab clock, the count and the time of the newest order
        as JSON. The drill never restores into the database orders: exit 2
        for it or for a name that is no database name. Exit 3 when there is
        no backup yet, and 1 when the restore or the count fails.
    stop SERVER fast|kill
        Stop SERVER of the pair, lab-pg-primary or lab-pg-standby, through
        its control program. fast is a planned stop: the primary sends the
        last of its changes to the standby, then stops. kill is a crash.
    pause SERVER
        Pause the copy of the primary on SERVER, the standby: it keeps
        running with what it has, and takes no new changes.

stop and pause print the state of the server as JSON. They exit 1 when the
control program refuses the call or does not answer, and 2 when the run
lacks the settings of the lab: the address of each control program and
the control token of the pair, in LAB_PG_PRIMARY_URL, LAB_PG_STANDBY_URL
and LAB_CONTROL_TOKEN. The lab sets them in the environment of the run, so
the experiment and its journal never hold the token, and this program
never prints it.

psql and the plugin log in as the superuser postgres with the password of
the environment of the run (PGPASSWORD and TUMULT_PG_PASSWORD), which the
lab sets and the experiment never holds. The restore script is read from
the plugins folder of the image, or from the first folder in
TUMULT_PLUGIN_PATH when a test names one.
"""

import json
import os
import re
import subprocess
import sys
import time
import urllib.request
from pathlib import Path
from typing import Any
from urllib.error import HTTPError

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
POLL_S = 0.5
TIMEOUT_S = 3
# A fast stop may take the 10 s grace of the control program, then a kill.
CONTROL_TIMEOUT_S = 30
# The setting that holds the address of the control program of each server.
SERVERS = {
    "lab-pg-primary": "LAB_PG_PRIMARY_URL",
    "lab-pg-standby": "LAB_PG_STANDBY_URL",
}
# What a step prints of the answer of a control program.
SHOWN = ("state", "replication", "changed", "escalated")
# Calls to the orders app and the pair of the lab go straight to them,
# never to a proxy.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
USAGE = (
    "usage: dr_activity.py health URL | wait-down URL SECONDS | "
    "writes-to URL SECONDS | restore-if-lost HOST DATABASE BACKUP | "
    "restore-check HOST DATABASE BACKUP | "
    "stop SERVER fast|kill | pause SERVER\n"
    "SERVER is lab-pg-primary or lab-pg-standby."
)


def _body(raw: bytes) -> dict[str, Any]:
    """The JSON object of an answer; empty when the answer is no JSON object."""
    try:
        found = json.loads(raw or b"{}")
    except ValueError:
        return {}
    return found if isinstance(found, dict) else {}


def _health(url: str) -> tuple[int, dict[str, Any]]:
    """The HTTP status and the body of the health of the orders app; 0 and
    no body when it does not answer."""
    try:
        # The address is the orders app of the lab, from the experiment.
        with OPENER.open(
            url.rstrip("/") + "/health", timeout=TIMEOUT_S
        ) as answer:  # nosec B310
            return int(answer.status), _body(answer.read())
    except HTTPError as error:
        return error.code, _body(error.read())
    except OSError:
        return 0, {}


def status(url: str) -> int:
    """The HTTP status of the health of the orders app; 0 when it does not answer."""
    return _health(url)[0]


def wait_down(url: str, seconds: float) -> str:
    """`lost` once the orders app stops taking orders, else `still-up`."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if status(url) == 503:
            return "lost"
        time.sleep(POLL_S)
    return "still-up"


def writes_to(url: str, seconds: float) -> str:
    """The server the orders app writes to once it takes orders, else `none`."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        code, body = _health(url)
        if code == 200 and isinstance(body.get("server"), str):
            return body["server"]
        time.sleep(POLL_S)
    return "none"


def control(server: str, call: str, body: dict[str, Any]) -> int:
    """POST `body` to `call` of the control program of `server`, with the
    control token of the run; print the state of the server."""
    url = os.environ.get(SERVERS[server], "")
    token = os.environ.get("LAB_CONTROL_TOKEN", "")
    if not url.startswith("http://") or not token:
        print(
            f"The run has no address of {server} or no control token of the "
            "pair. The DR lab gives both to each run of a lesson.",
            file=sys.stderr,
        )
        return 2
    request = urllib.request.Request(
        url.rstrip("/") + call,
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    # The token goes to the control program only, never on a redirect.
    request.add_unredirected_header("Authorization", "Bearer " + token)
    try:
        # The address is a control program of the lab, set by the lab.
        with OPENER.open(request, timeout=CONTROL_TIMEOUT_S) as answer:  # nosec B310
            code, found = int(answer.status), _body(answer.read())
    except HTTPError as error:
        code, found = error.code, _body(error.read())
    except OSError as error:
        reason = getattr(error, "reason", error)
        print(f"{server} did not answer {call}: {reason}", file=sys.stderr)
        return 1
    if code != 200:
        why = found.get("error") or "no reason given"
        print(f"{server} answered {call} with HTTP {code}: {why}", file=sys.stderr)
        return 1
    shown = {key: found[key] for key in SHOWN if key in found}
    print(json.dumps({"server": server} | shown))
    return 0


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
    folders = os.environ.get("TUMULT_PLUGIN_PATH") or PLUGINS_OF_THE_IMAGE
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
        case ["health", url]:
            print(status(url))
            return 0
        case ["wait-down", url, seconds]:
            print(wait_down(url, float(seconds)))
            return 0
        case ["writes-to", url, seconds]:
            print(writes_to(url, float(seconds)))
            return 0
        case ["restore-if-lost", host, database, backup]:
            return restore_if_lost(host, database, Path(backup))
        case ["restore-check", host, database, backup]:
            return restore_check(host, database, Path(backup))
        case ["stop", server, ("fast" | "kill") as mode] if server in SERVERS:
            return control(server, "/stop", {"mode": mode})
        case ["pause", server] if server in SERVERS:
            return control(server, "/pause", {})
    print(USAGE, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
