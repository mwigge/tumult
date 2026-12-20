#!/usr/bin/env python3
"""Count the process steps Tumult ships, and hold their count down.

Usage: python3 scripts/check-process-steps.py [--list GROUP|all] [--check]

The script reads each `type: process` step in the files git tracks: TOON,
YAML and Markdown, and TOON text inside shell, Python and TypeScript. Rust
files are left out. Each step gets the place it ships in (the demo, the
examples, a lab, a template, the docs, ...) and the group of what it does.

A step that stays a process step for a reason gets a group of its own that
names the reason, such as a lab control call that sends the token of the
run. A step that matches no group is UNSORTED.

`--check` compares the counts with scripts/process-steps.json. It fails
when a count of a group in a place goes up, when a group that moved to
Tumult's own tools is not zero, and when a step is UNSORTED. A lower
count passes: write the new counts with `--write`.
"""

import argparse
import collections
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
COUNTS = ROOT / "scripts" / "process-steps.json"
TEXT = (".toon", ".md", ".yaml", ".yml", ".in", ".sh", ".py", ".ts", ".js", ".html")
# The tests of this script write steps of every kind on purpose.
SELF_TEST = "scripts/test-check-process-steps.py"

# (place, path pattern). The first match wins.
PLACES = [
    ("demo", r"^demo/experiments/"),
    ("kronika demo", r"^demo/kronika/"),
    ("examples", r"^examples/"),
    ("gamedays", r"^gamedays/"),
    (
        "labs",
        r"^(chaos-lab/agent|dr-lab/drlab|perf-lab/perflab|resilience-lab/reslab)/",
    ),
    ("templates", r"^tumult-authoring/src/templates/"),
    ("docs", r"^docs/|\.md$"),
    ("proofs+shots", r"^scripts/"),
    ("test data", r""),
]

# The groups that moved to tumult-http, tumult-hold, the native tools and
# the bundled scripts. Each must stay at zero in every place.
MOVED = (
    "HTTP check",
    "lab control call (HTTP POST)",
    "wait for an HTTP state",
    "hold, then an HTTP check",
    "sleep or hold",
    "bundled script by its path",
    "container control",
    "tumult's own command",
    "remote shell (ssh)",
    "load tool",
    "container fault (pumba)",
    "database question",
    "redis",
    "kafka question or start",
    "host network",
)

# Steps that stay process steps, each group with why: (group, file
# pattern, pattern on "program arguments"). These come first.
KEPT = [
    (
        "lab step that writes lab evidence",
        r"^chaos-lab/",
        r"helper\}, \"?(steady|during|recovery|inject|reset)\b",
    ),
    (
        "lab control call with a secret (a secret goes only to a listed host,"
        " and lab tests run the shop on loopback at random ports)",
        r"",
        r"helper\}, \"?(slow-payments|payment-reset|shop-build|fault|reset|pause|stop)\b",
    ),
    ("lab step whose output a lesson checks", r"", r"helper\}, \"?(writes-to|paid)\b"),
    ("lab step whose output a guard reads", r"", r"helper\}, \"?shop-health\b"),
    (
        "lab step that puts a path after a lab value",
        r"",
        r"helper\}, \"?(health|wait-down)\"?, \"?\$\{orders\}",
    ),
    ("hold of a length the proof sets", r"", r"PROOF_HOLD_S"),
    ("HTTP check with a URL the shell builds", r"", r"curl .*\$id\b"),
    (
        "container step that takes any state",
        r"",
        r"\bdocker (unpause|stop|kill -s SIGCONT) [\w.${}-]+ (2>/dev/null )?\|\| true"
        r"|docker inspect -f",
    ),
    (
        "Pumba stress with the stress-ng image of the lab (stress-container"
        " takes no image)",
        r"",
        r"alexei-led/pumba\S* stress --stress-image ",
    ),
    (
        "Pumba run by name, which a rollback stops (the plugin names no Pumba"
        " container)",
        r"",
        r"--name tumult-[\w-]+ .*alexei-led/pumba",
    ),
    (
        "MySQL inside its container (tumult-db-mysql has no container mode)",
        r"",
        r"docker exec docker-mysql-1 (sh -c \\?\"?)?mysql ",
    ),
    (
        "database drop of the restore lesson (no function drops a database)",
        r"",
        r"DROP DATABASE",
    ),
    (
        "tc through sudo (the plugin runs tc as the user of Tumult)",
        r"",
        r"\bsudo tc qdisc\b",
    ),
    (
        "raw socket check of a paused Redis (redis-cli waits for an answer)",
        r"",
        r"/dev/tcp/127\.0\.0\.1/16379",
    ),
    (
        "query time the shell measures (no function times a query)",
        r"",
        r"psql -tAc 'SELECT 1'",
    ),
    ("Kafka broker start (no function starts a broker)", r"", r"kafka-server-start"),
    (
        "redis-cli in the post on the format (it shows the process provider,"
        " and a key outside tumult:)",
        r"^docs/blog/05-",
        r"redis-cli",
    ),
    (
        "host facts of the starter template (no tool of Tumult reads them)",
        r"/templates/starter\.toon$",
        r"",
    ),
    (
        "Windows service query (tumult-windows has no such function)",
        r"",
        r"\bsc query\b",
    ),
]

# (group, pattern on "program arguments"). The first match wins.
GROUPS = [
    ("tumult's own command", r"tumult agentic "),
    ("remote shell (ssh)", r"\bssh -i "),
    (
        "bundled script by its path",
        r"plugins(_dir\})?/tumult-[a-z-]+/(actions|probes|drivers)/",
    ),
    ("container fault (pumba)", r"alexei-led/pumba"),
    ("load tool", r"\bk6 run "),
    ("kafka question or start", r"/opt/kafka/bin/"),
    (
        "database change",
        r"pg_terminate_backend|DROP DATABASE|restore-if-lost|KILL"
        r"|docker restart (demo|docker)-postgres",
    ),
    ("redis", r"redis-cli|/dev/tcp/127\.0\.0\.1/16379"),
    ("database question", r"pg_isready|\bpsql\b|\bmysql\b"),
    (
        "lab control call (HTTP POST)",
        r"helper\}, \"?(inject|reset|fault|slow-payments|payment-reset|pause|stop)\b"
        r"|\"-X\", \"POST\"",
    ),
    ("wait for an HTTP state", r"until \[ .*curl|helper\}, (wait-down|writes-to)"),
    ("hold, then an HTTP check", r"\bsleep \S+ && curl\b"),
    (
        "HTTP check",
        r"\bcurl\b|helper\}, \"?(steady|during|recovery|health|ready|checkout|paid"
        r"|shop-health|shop-build)\b",
    ),
    (
        "container control",
        r"\bdocker (pause|unpause|stop|start|restart|kill|inspect)\b|^docker ",
    ),
    ("host stress", r"stress-ng|while :; do :; done|sh -c true"),
    ("host network", r"\btc qdisc\b|\bping -c\b|\bdig \+|getent hosts"),
    (
        "local worker process",
        r"worker\.pid|heartbeat|jobs;|pkill|pgrep|setsid sleep|ps -o pid",
    ),
    (
        "local file work",
        r"kd-demo|cat state|cat /tmp/|> state|df -P|lab\}/|PROOF_|\$\{file\}|@PROOF_DIR@"
        r"|^rm |events\.log|read-markers",
    ),
    ("sleep or hold", r"helper\}, \"?hold|^sleep |\bsleep "),
    ("placeholder or host facts", r"\becho\b|^uname|/proc/|\btrue\b|^cmd "),
]


def place_of(name):
    return next(place for place, rx in PLACES if re.search(rx, name))


def group_of(step):
    text = f"{step['path']} {step['args']}".strip()
    for group, files, rx in KEPT:
        if re.search(files, step["file"]) and re.search(rx, text):
            return group
    return next((group for group, rx in GROUPS if re.search(rx, text)), "UNSORTED")


def tracked(tree):
    done = subprocess.run(
        ["git", "-C", str(tree), "ls-files"], capture_output=True, text=True, check=True
    )
    return done.stdout.splitlines()


def indent(line):
    return len(line) - len(line.lstrip())


def steps_of(name, text):
    """Each process step of one file: its line, program and arguments."""
    lines = text.split("\n")
    for at, line in enumerate(lines):
        if not re.match(r'^\s*(- )?type:\s+"?process"?\s*$', line):
            continue
        depth = indent(line)
        first, last = at, at + 1
        while (
            first > 0 and lines[first - 1].strip() and indent(lines[first - 1]) >= depth
        ):
            first -= 1
        while (
            last < len(lines) and lines[last].strip() and indent(lines[last]) >= depth
        ):
            last += 1
        block = lines[first:last]
        path, args = None, []
        for k, own in enumerate(block):
            if found := re.match(r'^\s*path: "?(.*?)"?\s*$', own):
                path = path or found.group(1)
            if found := re.match(r"^(\s*)arguments(?:\[\d+\])?:\s*(.*)$", own):
                args = [found.group(2).strip()]
                for more in block[k + 1 :]:
                    if indent(more) <= len(found.group(1)):
                        break
                    args.append(more.strip())
        yield {
            "file": name,
            "line": at + 1,
            "path": path or "",
            "args": " ".join(filter(None, args)),
        }


def all_steps(tree):
    """Every process step of the files git tracks in `tree`."""
    steps = []
    for name in tracked(tree):
        if not name.endswith(TEXT) or name == SELF_TEST:
            continue
        try:
            text = (tree / name).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError) as error:
            print(f"not read: {name}: {error}", file=sys.stderr)
            continue
        steps.extend(steps_of(name, text))
    for step in steps:
        step["place"] = place_of(step["file"])
        step["group"] = group_of(step)
    return steps


def counts_of(steps):
    """The steps of each group in each place: {group: {place: count}}."""
    found = collections.defaultdict(collections.Counter)
    for step in steps:
        found[step["group"]][step["place"]] += 1
    return {
        group: dict(sorted(places.items())) for group, places in sorted(found.items())
    }


def problems(counts, held):
    """Why `counts` does not pass against the counts `held`."""
    found = []
    for group, places in counts.items():
        if group == "UNSORTED":
            found.append(f"{sum(places.values())} steps match no group")
            continue
        for place, count in places.items():
            if group in MOVED:
                found.append(
                    f"{group} in {place}: {count} steps; use tumult-http, tumult-hold, "
                    "a native tool or a bundled script"
                )
                continue
            most = held.get(group, {}).get(place, 0)
            if count > most:
                found.append(f"{group} in {place}: {count} steps, at most {most}")
    return found


def table(counts):
    places = [place for place, _ in PLACES]
    width = max(len(group) for group in counts) + 2
    print(" " * width + "".join(f"{p[:13]:>14}" for p in places) + f"{'all':>7}")
    total = collections.Counter()
    for group, cells in counts.items():
        print(
            f"{group:<{width}}"
            + "".join(f"{cells.get(p) or '.':>14}" for p in places)
            + f"{sum(cells.values()):>7}"
        )
        total.update(cells)
    print(
        f"{'sum':<{width}}"
        + "".join(f"{total[p]:>14}" for p in places)
        + f"{sum(total.values()):>7}"
    )


def main(argv=None):
    ask = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ask.add_argument("--tree", type=pathlib.Path, default=ROOT)
    ask.add_argument(
        "--list", metavar="GROUP", help="print the steps of one group, or all"
    )
    ask.add_argument(
        "--check", action="store_true", help="compare with the held counts"
    )
    ask.add_argument("--write", action="store_true", help="write the counts as held")
    asked = ask.parse_args(argv)

    steps = all_steps(asked.tree)
    if asked.list:
        for step in steps:
            if asked.list in ("all", step["group"]):
                print(
                    f"{step['group']} | {step['place']} | {step['file']}:{step['line']} | "
                    f"{step['path']} | {step['args'][:200]}"
                )
        return 0
    counts = counts_of(steps)
    if asked.write:
        COUNTS.write_text(json.dumps(counts, indent=1) + "\n", encoding="utf-8")
    if not asked.check:
        table(counts)
        return 0
    held = json.loads(COUNTS.read_text(encoding="utf-8"))
    found = problems(counts, held)
    for problem in found:
        print(problem, file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
