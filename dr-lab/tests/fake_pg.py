"""Stand-ins for the postmaster and for pg_basebackup in the control tests.

serve PGDATA: acts like a postmaster. It writes postmaster.pid with its own
pid and a status line ("starting", then "ready", for a hot standby too),
starts child processes like backends, counts SIGHUP reloads, and on SIGINT
ends its children and exits 0, like a fast shutdown.

copy PGDATA COUNTER FAILURES [--hang]: acts like pg_basebackup. It fails the
first FAILURES calls, then writes PG_VERSION and postgresql.conf. With
--hang, the calls after the failures wait for a primary that never answers.
"""

import argparse
import os
import signal
import subprocess
import sys
import time
from pathlib import Path


def write_pid_file(pgdata: Path, pid: int, status: str) -> None:
    lines = [str(pid), str(pgdata), str(int(time.time())), "5432", "/tmp", "*"]
    lines += ["0", status.ljust(8)]
    partial = pgdata / "postmaster.pid.partial"
    partial.write_text("\n".join(lines) + "\n")
    os.replace(partial, pgdata / "postmaster.pid")


def serve(args: argparse.Namespace) -> int:
    pgdata = Path(args.pgdata)
    if args.exit_after == 0:
        return args.exit_code
    children = [
        subprocess.Popen(
            [sys.executable, "-c", "import time; time.sleep(600)"],
            start_new_session=True,
        )
        for _ in range(args.children)
    ]
    (pgdata / "children").write_text(" ".join(str(c.pid) for c in children))
    stopping: list[int] = []

    def on_int(signum: int, frame: object) -> None:
        stopping.append(signum)

    def on_hup(signum: int, frame: object) -> None:
        with (pgdata / "reloads").open("a") as reloads:
            reloads.write("hup\n")

    signal.signal(signal.SIGINT, signal.SIG_IGN if args.ignore_int else on_int)
    signal.signal(signal.SIGHUP, on_hup)
    started = time.monotonic()
    if args.foreign_pid_for:
        # Another server holds the pid file first, as the temporary server of
        # the image entrypoint does while it makes a new data directory.
        write_pid_file(pgdata, os.getppid(), "ready")
    shown = ""
    while True:
        elapsed = time.monotonic() - started
        if stopping:
            write_pid_file(pgdata, os.getpid(), "stopping")
            for child in children:
                child.terminate()
                child.wait()
            (pgdata / "postmaster.pid").unlink()
            return 0
        if args.exit_after is not None and elapsed >= args.exit_after:
            return args.exit_code
        if elapsed >= args.foreign_pid_for:
            status = "starting"
            if elapsed >= args.foreign_pid_for + args.ready_after:
                # A hot standby says ready too, as a primary does.
                status = "ready"
            if status != shown:
                write_pid_file(pgdata, os.getpid(), status)
                shown = status
        time.sleep(0.01)


def copy(args: argparse.Namespace) -> int:
    pgdata = Path(args.pgdata)
    counter = Path(args.counter)
    count = int(counter.read_text()) + 1 if counter.exists() else 1
    counter.write_text(str(count))
    if args.hang and count > args.failures:
        time.sleep(60)
    if count <= args.failures:
        # pg_basebackup names the error first and ends with a hint.
        print("pg_basebackup: error: could not connect to the primary", file=sys.stderr)
        print("\tIs the server running on that host?", file=sys.stderr)
        return 1
    (pgdata / "PG_VERSION").write_text("16\n")
    (pgdata / "postgresql.conf").write_text("listen_addresses = '*'\n")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    server = commands.add_parser("serve")
    server.add_argument("pgdata")
    server.add_argument("--ready-after", type=float, default=0.1)
    server.add_argument("--children", type=int, default=2)
    server.add_argument("--ignore-int", action="store_true")
    server.add_argument("--exit-after", type=float)
    server.add_argument("--exit-code", type=int, default=3)
    server.add_argument("--foreign-pid-for", type=float, default=0.0)
    copier = commands.add_parser("copy")
    copier.add_argument("pgdata")
    copier.add_argument("counter")
    copier.add_argument("failures", type=int)
    copier.add_argument("--hang", action="store_true")
    args = parser.parse_args()
    return serve(args) if args.command == "serve" else copy(args)


if __name__ == "__main__":
    sys.exit(main())
