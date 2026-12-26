#!/usr/bin/env python3
"""Record the terminal demo of tumult.rs from a real session, and make the
terminal pictures of the docs.

`shoot.sh cast` records the demo against the docs daemon. Every
command below runs for real with the tumult CLI of the work dir, and every
line of output in the recording is what the command printed. Only the
typing and the pauses are paced by this script. JSON log lines on stderr
are left out.

The commands run in the work dir with relative paths, so no path of the
machine shows in the recording.

record() writes an asciinema v2 file, the format the player of the site
reads.

terminals() runs the commands of each entry of shots.json with `by`
terminal, and writes the command lines and what they printed to
<work>/terminal/<name>.html, one look for every terminal picture. shoot.mjs
takes the picture of that page. An entry holds:

  run      the command lines, each run by bash in <work>/clone, a folder with
           the folders of this repository, so every path is a relative one
  prepare  command lines that run first and that the picture leaves out
  kept     read the output from this log of the work dir: the command ran
           before
  alone    true: with no daemon, and a new lake of its own
  lake     the file name of the lake in the home of the stack that it reads
  between  two texts: keep the lines of the output from the first one that
           holds the first text to the next one that holds the second
  tail     keep the last lines of the output of each command only
  exit     the exit code of the last command (default 0)
  shows    texts the output must hold
"""

from __future__ import annotations

import html
import json
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from data import EXPERIMENTS, PROOF, ROOT, Stack, log, wait_ready

WIDTH, HEIGHT = 110, 35
COPPER = "\x1b[38;5;173m"
DIM = "\x1b[2m"
BOLD = "\x1b[1m"
GREEN = "\x1b[1;32m"
RESET = "\x1b[0m"
# The checkout build the session tests: 3 ms, and every 6th request 60 ms.
BUILD = ("3", "6", "60")


class Cast:
    """The events of one recording, with a clock of their own."""

    def __init__(self, stack: Stack):
        self.stack = stack
        self.events: list[list] = []
        self.clock = 0.6

    def emit(self, text: str, pause: float = 0.0) -> None:
        self.clock += pause
        self.events.append([round(self.clock, 3), "o", text])

    def section(self, title: str) -> None:
        rule = "─" * max(0, WIDTH - len(title) - 6)
        self.emit("\r\n", 0.8)
        self.emit(f"{COPPER}{BOLD}── {title} {RESET}{DIM}{rule}{RESET}\r\n", 0.05)
        self.emit("", 0.7)

    def comment(self, text: str) -> None:
        self.emit(f"{DIM}# {text}{RESET}\r\n", 0.5)

    def type_command(self, command: str) -> None:
        self.emit(f"{GREEN}❯{RESET} ", 0.4)
        for char in command:
            self.emit(char, 0.03 if char == " " else 0.018)
        self.emit("\r\n", 0.35)

    def line(self, text: str) -> None:
        """One line of output, wrapped at a space to the width of the cast."""
        while len(text) > WIDTH - 2:
            cut = text.rfind(" ", 0, WIDTH - 2)
            cut = cut if cut >= 40 else WIDTH - 2
            self.emit(text[:cut] + "\r\n", 0.02)
            text = "    " + text[cut:].lstrip()
        self.emit(text + "\r\n", 0.028)

    def run(self, *args: str, keep: str = "", pause: float = 1.6) -> None:
        """Type `tumult <args>`, run it in the work dir and show its output."""
        self.type_command(" ".join(("tumult", *args)))
        done = subprocess.run(
            [self.stack.tumult, *args],
            cwd=self.stack.work,
            env=self.stack.cli_env(),
            capture_output=True,
            text=True,
            check=False,
        )
        lines = (done.stdout + done.stderr).splitlines()
        lines = [line for line in lines if line.strip() and not line.startswith("{")]
        if keep:
            lines = [line for line in lines if line.startswith(tuple(keep.split("|")))]
        if not lines:
            raise SystemExit(f"tumult {' '.join(args)} printed nothing to show")
        for line in lines:
            self.line(line)
        self.emit("", pause)

    def write(self, path: Path) -> None:
        header = {
            "version": 2,
            "width": WIDTH,
            "height": HEIGHT,
            "timestamp": int(time.time()),
            "env": {"SHELL": "/bin/bash", "TERM": "xterm-256color"},
        }
        lines = [json.dumps(header)] + [json.dumps(event) for event in self.events]
        path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def session(cast: Cast, port: int) -> None:
    cast.section("tumult 3.0 · run · measure · judge · report")
    cast.run("--version", pause=0.8)

    cast.section("1 · run a soak against the new checkout build")
    cast.comment("24 seconds of load on checkout 1.3.0; the journal goes to the daemon")
    cast.run(
        "run",
        "checkout-soak.toon",
        "--var",
        f"port={port}",
        "--journal-path",
        "checkout-soak.journal.toon",
        "--force",
        keep="Running|Status|Hypothesis|Objectives|Load|Ingested",
    )

    cast.section("2 · did the new build get slower?")
    cast.comment("the daemon compares the two latest versions of checkout")
    cast.run("perf", "checkout", "--env", "demo", pause=2.6)

    cast.section("3 · may the message queue ship?")
    cast.run("gate", "message-queue", pause=2.2)

    cast.section("4 · one file for the reviewer")
    cast.run("report", "checkout-soak.journal.toon", "--output", "checkout-soak.html")

    cast.emit("\r\n", 1.0)
    cast.emit(
        f"{COPPER}{BOLD}every verdict comes from stored evidence: tumult.rs{RESET}\r\n",
        0.1,
    )
    cast.emit("", 2.5)


def record(work: Path, out: Path) -> int:
    stack = Stack(work)
    shutil.copy(EXPERIMENTS / "checkout-soak.toon", stack.work / "checkout-soak.toon")
    port = stack.target_port
    with (stack.work / "cast-service.log").open("w") as service_log:
        service = subprocess.Popen(
            [sys.executable, str(PROOF / "target.py"), str(port), *BUILD],
            stdout=service_log,
            stderr=subprocess.STDOUT,
        )
    try:
        wait_ready(port)
        cast = Cast(stack)
        session(cast, port)
    finally:
        service.terminate()
        service.wait(timeout=10)
    cast.write(out)
    sys.stdout.write(
        f"   cast: {out.name}, {len(cast.events)} events, {cast.clock:.0f} s\n"
    )
    return 0


# --- The terminal pictures --------------------------------------------------

ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
# A line of the structured log, which goes to stderr next to the output.
LOG_LINE = re.compile(r'\{"timestamp":|\d{4}-\d\d-\d\dT\S+Z\s+(INFO|WARN|DEBUG)\s')
PAGE = """<!doctype html>
<html lang="en"><meta charset="utf-8"><title>{name}</title>
<style>
body {{ margin: 0; background: #ffffff; }}
.terminal {{ width: 1160px; box-sizing: border-box; background: #14181f; color: #d8dee6;
  padding: 24px 28px; font: 15px/1.55 "DejaVu Sans Mono", "Noto Sans Mono", monospace; }}
.terminal pre {{ margin: 0; font: inherit; white-space: pre-wrap; overflow-wrap: anywhere; }}
.command {{ color: #ffffff; font-weight: 600; }}
.command::before {{ content: "$ "; color: #7bd88f; }}
.command + .output {{ margin-bottom: 14px; }}
.output:last-child {{ margin-bottom: 0; }}
</style>
<div class="terminal">{body}</div></html>
"""


def clone(stack: Stack) -> Path:
    """A folder that looks like a clone: the folders of the repository, its
    Makefile, and room for the files that the commands write."""
    folder = stack.work / "clone"
    folder.mkdir(exist_ok=True)
    for entry in ROOT.iterdir():
        link = folder / entry.name
        if entry.is_dir() and not entry.name.startswith(".") and not link.exists():
            link.symlink_to(entry)
    if not (folder / "Makefile").exists():
        (folder / "Makefile").symlink_to(ROOT / "Makefile")
    return folder


def shell(stack: Stack, command: str, shot: dict) -> tuple[int, list[str]]:
    """Run one command line; its exit code and the lines it printed."""
    env = stack.cli_env()
    env["PATH"] = f"{Path(stack.tumult).parent}:{env['PATH']}"
    env["TOKEN"] = env["TUMULT_DAEMON_TOKEN"]
    if shot.get("alone"):
        env["TUMULT_LAKE_PATH"] = str(stack.home / f"{shot['name']}.duckdb")
        for key in ("TUMULT_DAEMON_URL", "TUMULT_DAEMON_TOKEN"):
            del env[key]
    if "lake" in shot:
        env["TUMULT_LAKE_PATH"] = str(stack.home / shot["lake"])
    # What the commands of the docs do not ask for stays out of the output.
    env.update(TUMULT_OTEL_ENABLED="false", RUST_LOG="error", NO_COLOR="1")
    env["LC_ALL"] = "C.UTF-8"
    done = subprocess.run(
        ["bash", "-c", command],
        cwd=clone(stack),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        check=False,
    )
    lines = ANSI.sub("", done.stdout).rstrip("\n").split("\n")
    if done.returncode != shot.get("exit", 0):
        log(f"{command} ended with {done.returncode}: {lines[-1][-400:]}")
    return done.returncode, [line for line in lines if not LOG_LINE.match(line)]


def kept_lines(stack: Stack, name: str) -> list[str]:
    """The output of a command that ran before, from its log in the work dir."""
    text = (stack.work / name).read_text(encoding="utf-8", errors="replace")
    return ANSI.sub("", text).rstrip("\n").split("\n")


def part_of(lines: list[str], first: str, last: str) -> list[str]:
    """The lines from the first that holds `first` to the next that holds
    `last`; none when the output has no such part."""
    start = next((n for n, line in enumerate(lines) if first in line), len(lines))
    end = next((n for n, line in enumerate(lines[start:], start) if last in line), -1)
    return lines[start : end + 1]


def terminal(stack: Stack, shot: dict) -> str | None:
    """Write the page of one terminal picture. What is wrong, or None."""
    for command in shot.get("prepare", []):
        code, lines = shell(stack, command, shot)
        if code != 0:
            return f"{command} ended with {code}: {' '.join(lines)[-300:]}"
    body, code, printed = "", 0, ""
    for command in shot["run"]:
        if "kept" in shot:
            lines = kept_lines(stack, shot["kept"])
        else:
            code, lines = shell(stack, command, shot)
        lines = part_of(lines, *shot["between"]) if "between" in shot else lines
        lines = lines[-shot["tail"] :] if "tail" in shot else lines
        text = "\n".join(lines)
        printed += text + "\n"
        body += f'<pre class="command">{html.escape(command)}</pre>'
        body += f'<pre class="output">{html.escape(text)}</pre>' if text else ""
    folder = stack.work / "terminal"
    folder.mkdir(exist_ok=True)
    page = PAGE.format(name=html.escape(shot["name"]), body=body)
    (folder / f"{shot['name']}.html").write_text(page, encoding="utf-8")
    if code != shot.get("exit", 0):
        return f"{shot['run'][-1]} ended with {code}: {printed[-300:]}"
    for text in shot.get("shows", []):
        if text not in printed:
            return f"the output does not hold {text!r}: {printed[-600:]}"
    return None


def terminals(stack: Stack, entries: list[dict]) -> int:
    """The page of each terminal picture of `entries`; how many failed. A
    page that failed goes away, so no picture of it is taken."""
    failed = 0
    for shot in entries:
        if shot.get("by") != "terminal":
            continue
        wrong = terminal(stack, shot)
        if wrong is None:
            log(f"ran {'; '.join(shot['run'])}")
            continue
        failed += 1
        page = stack.work / "terminal" / f"{shot['name']}.html"
        if page.is_file():
            page.replace(page.with_suffix(".failed.html"))
        sys.stdout.write(f"   FAIL: {shot['name']}: {wrong}\n")
    return failed
