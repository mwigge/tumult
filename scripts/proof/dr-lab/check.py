#!/usr/bin/env python3
"""The checks of scripts/proof/dr-lab/proof.sh against the running compose
project tumult-demo: the DR lab runs its lesson Back up and restore in the
labs shell, the run lands in Krönika under Tumult Learning Lab, the lesson
RTO and RPO in depth measures the wait in its RTO, the lesson A missed
target misses its RPO on purpose and is done, the lesson A planned
switchover moves the primary role to the standby and loses nothing, the
lesson A failover after a crash loses the writes the standby had not
copied, each of the two leaves the pair a primary and a streaming standby
again, the drill by hand restores the backup into a check database, its
record goes to Krönika as learner and the reviewer verifies it there, the
record counts for DORA Art. 12(2) of Tumult Learning Lab, Read it like an
auditor plans the fix of the missed target in Krönika as learner and each
of its answers is what Krönika shows, Reset puts the pair back after a
failover by hand, a stopped run leaves the orders app taking orders, and
make lab-reset LAB=dr keeps the runs, the record and the plan of Krönika.
The verdict of each run says what tumult slo check found against the SLO
of the orders app: met or missed, in words.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there. The stages keep the ids of their runs in Krönika in the
copy, so a later stage can ask for them.

    python3 scripts/proof/dr-lab/check.py STAGE --clone PATH

STAGE is lesson, rto-rpo, missed-target, switchover, failover, drill,
auditor, reset, stop or after-reset.
"""

import argparse
import http.cookiejar
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

PROJECT = "tumult-demo"
# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

SHELL = ports.url("LABS_PORT", "")
LAB = SHELL + "/dr"
DEMO_LEI = "529900T8BM49AURSDO55"
LAB_LEI = "TMLT00LEARNLAB000165"
FILES = ("demo", "kronika", "labs")
LESSON = "backup-restore"
# For each lesson: the place of its right answer, the status Tumult gives
# its run, and the range of its RTO and of its RPO in seconds. Lesson 2
# waits 6 s before its restore, so its RTO is 5 s or more. Lesson 3 loses
# 15 s of orders, over its RPO target of 10 s, so Tumult marks it deviated.
# Lesson 4 stops the primary as planned and loses nothing. Lesson 5 crashes
# it after 4 s of writes the standby did not copy.
LESSONS = {
    "backup-restore": (1, "completed", (1, 30), (3, 10)),
    "rto-rpo": (1, "completed", (5, 20), (3, 10)),
    "missed-target": (1, "deviated", (5, 20), (11, 60)),
    "switchover": (0, "completed", (1, 30), (0, 0)),
    "failover": (2, "completed", (1, 30), (3, 10)),
}
# The check of lessons 4 and 5 that reads where the orders app writes.
WRITES_TO = "step.orders-app-writes-to-the-standby.body.server"
# The one SLO of the orders app, and what tumult slo check may say of a run:
# each lesson reads the orders app with its probe orders-app, and loses it
# on purpose for a while.
SLO = "lab-orders-availability"
SLO_RESULTS = ("met", "missed")
# The hooks of lessons 4 and 5, before and after the run: Reset the lab.
PAIR_HOOKS = [
    f"{moment} the run: {target} answered {call} with HTTP 200."
    for moment in ("Before", "After")
    for target, call in (
        ("lab-pg-standby", "/stop"),
        ("lab-pg-primary", "/start"),
        ("lab-pg-standby", "/reset"),
    )
]
RIGHT = LESSONS[LESSON][0]
WANTED = {
    "tumultd": "healthy",
    "lab-setup": "exited 0",
    "dr-setup": "exited 0",
    "labs": "healthy",
    "lab-pg-primary": "healthy",
    "lab-pg-standby": "healthy",
    "dr-orders": "healthy",
}
DR_SERVICES = ("lab-pg-primary", "lab-pg-standby", "dr-orders")
RUNS_FILE = ".dr-proof-runs.json"
RECORDS_FILE = ".dr-proof-records.json"
# The drill by hand: its lesson, the right answers to its questions, and
# the record the lab enters for it.
DRILL = "manual-drill"
DRILL_ANSWERS = {"who-verifies": 1, "what-counts": 2}
DRILL_FORM = {
    "rto_target_s": 30,
    "data_verified": True,
    "findings": "",
    "action": "Back up the orders database every hour",
}
# Read it like an auditor: its lesson, and the days to the due date of the
# plan of the fix.
AUDITOR = "auditor"
PLAN_DAYS = 30
DAY_NS = 86_400 * 1_000_000_000
PLANS_FILE = ".dr-proof-plans.json"
STOP_AFTER_S = float(os.environ.get("DR_STOP_AFTER_S", "6"))
# A failover by hand from inside the labs container, which holds the
# control token and the password of the superuser: a crash of the primary,
# then pg_promote on the standby. Nothing of it is printed.
FAILOVER = """
import json, os, subprocess, urllib.request
token = open("/control/token").read().strip()
request = urllib.request.Request(
    "http://lab-pg-primary:8008/stop", data=json.dumps({"mode": "kill"}).encode(),
    headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
)
print(json.load(urllib.request.urlopen(request, timeout=60))["state"])
env = dict(os.environ, PGPASSWORD=open("/dr-secrets/postgres-password").read().strip())
promoted = subprocess.run(
    ["psql", "-h", "lab-pg-standby", "-U", "postgres", "-w", "-d", "postgres", "-tAc",
     "SELECT pg_promote(true, 30)"],
    env=env, capture_output=True, text=True, timeout=60,
)
print(promoted.stdout.strip() or promoted.stderr.strip())
"""


class Stack:
    """The compose project of the copy, Krönika and the labs shell, and the
    checks that ran."""

    def __init__(self, clone):
        self.path = Path(clone)
        self.compose = ["docker", "compose", "--env-file", str(self.path / ".env")]
        self.compose += ["-p", PROJECT]
        for name in FILES:
            self.compose += ["-f", str(self.path / f"docker/docker-compose.{name}.yml")]
        self.port = self.env("KRONIKA_HOST_HTTP_PORT") or "14318"
        self.kronika = f"http://127.0.0.1:{self.port}"
        self.admin = self.env("KRONIKA_BOOTSTRAP_TOKEN")
        self.browser = urllib.request.build_opener(
            urllib.request.ProxyHandler({}),
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()),
        )
        self.failed = 0

    def env(self, key):
        """The last value of `key` in the .env of the copy, or ''."""
        values = [
            line.split("=", 1)[1]
            for line in (self.path / ".env").read_text().splitlines()
            if line.startswith(key + "=")
        ]
        return values[-1] if values else ""

    def line(self, ok, text):
        print(("ok   " if ok else "FAIL ") + text, flush=True)
        if not ok:
            self.failed += 1
        return ok

    def run(self, *args, timeout=120, stdin=None):
        return subprocess.run(
            self.compose + list(args),
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
            input=stdin,
        )

    def services(self):
        """Each container of the project by service: its row of `ps`."""
        out = self.run("ps", "-a", "--format", "json").stdout.strip()
        if out.startswith("["):
            rows = json.loads(out)
        else:
            rows = [json.loads(line) for line in out.splitlines() if line.strip()]
        return {row["Service"]: row for row in rows}

    def request(self, url, body=None, token=None, opener=None, origin=None, timeout=30):
        """The status and the JSON answer of a request."""
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(url, data=data)
        if data is not None:
            request.add_header("Content-Type", "application/json")
        if origin:
            request.add_header("Origin", origin)
        if token:
            request.add_header("Authorization", "Bearer " + token)
        opener = opener or urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            with opener.open(request, timeout=timeout) as answer:
                status, text = answer.status, answer.read().decode()
        except urllib.error.HTTPError as error:
            status, text = error.code, error.read().decode()
        except OSError as error:
            return 0, {"error": str(error)}
        try:
            return status, json.loads(text)
        except ValueError:
            return status, {"text": text}

    def ask(self, path):
        """A request to Krönika with the token of admin."""
        return self.request(self.kronika + path, token=self.admin)

    def lab(self, path, body=None, timeout=30):
        """A request to the DR lab as a browser on this machine sends it."""
        origin = SHELL if body is not None else None
        return self.request(
            LAB + path, body, opener=self.browser, origin=origin, timeout=timeout
        )

    def open_lab(self):
        """Open the page, as a browser does first: the session a write needs."""
        self.lab("/api/status")

    def runs(self):
        path = self.path / RUNS_FILE
        return json.loads(path.read_text()) if path.exists() else {}

    def keep_run(self, name, run_id):
        runs = self.runs() | {name: run_id}
        (self.path / RUNS_FILE).write_text(json.dumps(runs))

    def records(self):
        path = self.path / RECORDS_FILE
        return json.loads(path.read_text()) if path.exists() else {}

    def keep_record(self, name, record_id):
        records = self.records() | {name: record_id}
        (self.path / RECORDS_FILE).write_text(json.dumps(records))

    def plans(self):
        path = self.path / PLANS_FILE
        return json.loads(path.read_text()) if path.exists() else {}

    def keep_plan(self, name, plan_id):
        plans = self.plans() | {name: plan_id}
        (self.path / PLANS_FILE).write_text(json.dumps(plans))

    def answers_of(self, lesson_id):
        """The place of the right answer of each question of a lesson with
        no run, from the lesson manifest of the copy."""
        manifest = json.loads((self.path / "dr-lab/drlab/lessons.json").read_text())
        lesson = next(item for item in manifest["lessons"] if item["id"] == lesson_id)
        return {
            question["id"]: question["choices"].index(question["answer"])
            for question in lesson["questions"]
        }

    def token_of(self, username):
        """A token that admin gives the user `username` for this check, as
        make lab-check gives one to learner; '' when Krönika refuses."""
        _, users = self.ask("/api/users")
        user_id = next(
            (u["id"] for u in users.get("users", []) if u.get("username") == username),
            "",
        )
        status, minted = self.request(
            self.kronika + "/api/tokens",
            {"name": f"dr-proof-{username}", "user_id": user_id},
            token=self.admin,
        )
        return minted.get("token", "") if status == 201 else ""


def state_of(row):
    if row["State"] == "exited":
        return f"exited {row.get('ExitCode')}"
    return row.get("Health") or row["State"]


def check_services(stack, wait=300):
    deadline = time.monotonic() + wait
    while True:
        rows = stack.services()
        states = {
            name: state_of(rows[name]) if name in rows else "missing" for name in WANTED
        }
        if states == WANTED or time.monotonic() >= deadline:
            break
        time.sleep(5)
    for name, want in WANTED.items():
        stack.line(states[name] == want, f"{name} is {want} (it is {states[name]})")
    rows = stack.services()
    for name in DR_SERVICES:
        published = [
            f"{entry['URL']}:{entry['PublishedPort']}"
            for entry in rows.get(name, {}).get("Publishers") or []
            if entry.get("PublishedPort")
        ]
        stack.line(not published, f"{name} publishes no port ({published})")


def pair_ready(stack, wait=60):
    """Wait until the primary takes writes, the standby streams and the
    orders app writes to the primary; the last answer of the lab."""
    deadline = time.monotonic() + wait
    while True:
        _, pair = stack.lab("/api/pair")
        primary = pair.get("primary") or {}
        standby = pair.get("standby") or {}
        orders = pair.get("orders") or {}
        good = (
            primary.get("takes_writes") is True
            and standby.get("replication") == "streaming"
            and standby.get("takes_writes") is False
            and orders.get("takes_orders") is True
            and str(orders.get("server", "")).startswith("lab-pg-primary:")
        )
        if good or time.monotonic() >= deadline:
            return good, pair
        time.sleep(2)


def check_shell(stack):
    status, labs = stack.request(SHELL + "/api/labs")
    paths = [lab.get("path") for lab in labs.get("labs", [])]
    stack.line(
        status == 200 and "dr/" in paths,
        f"the labs shell lists the DR lab at /dr/ ({paths})",
    )
    status, page = stack.request(LAB + "/")
    stack.line(
        status == 200 and "DR Lab" in page.get("text", ""),
        f"the shell serves the page of the lab at /dr/ ({status})",
    )
    stack.open_lab()
    _, health = stack.lab("/api/status")
    stack.line(
        health.get("engine", {}).get("available") is True
        and health.get("target") == {"healthy": True},
        f"the lab has Tumult and the pair ready ({health})",
    )
    good, pair = pair_ready(stack)
    stack.line(
        good,
        "the primary takes writes, the standby streams and the orders app "
        f"writes to the primary ({pair})",
    )
    _, plan = stack.lab("/api/reset")
    stack.line(
        plan.get("calls") == 4 and plan.get("hard") == "make lab-reset LAB=dr",
        "Reset of the DR lab makes three calls to the pair, then checks the "
        f"orders app ({plan})",
    )


def wait_for(stack, run_id, timeout_s):
    deadline = time.monotonic() + timeout_s
    record = {}
    while time.monotonic() < deadline:
        _, record = stack.lab(f"/api/runs/{run_id}")
        if record.get("finished_at"):
            break
        time.sleep(2)
    return record


def state_of_lesson(stack, lesson=LESSON):
    _, lessons = stack.lab("/api/lessons")
    states = {item["id"]: item["state"] for item in lessons.get("lessons", [])}
    return states.get(lesson)


def within(value, bounds):
    low, high = bounds
    return isinstance(value, (int, float)) and low <= value <= high


def slo_line_problem(record, slo, results):
    """Why the line of the SLO check of a run is not one of `results` for the
    SLO `slo`; None when it is."""
    check = record.get("slo_check")
    if not isinstance(check, dict):
        return "the run has no SLO check"
    if check.get("slo") != slo:
        return f"the SLO check names {check.get('slo')}, not {slo}"
    if check.get("result") not in results:
        wanted = " or ".join(str(result) for result in results)
        return (
            f"tumult slo check says {check.get('result')}, not {wanted}: "
            f"{check.get('words')}"
        )
    if not check.get("words"):
        return "the SLO check says nothing in words"
    return None


def run_lesson(stack, name, lesson=LESSON):
    """Predict and run the lesson through the shell; its finished record."""
    right, native, rto_range, rpo_range = LESSONS[lesson]
    state = state_of_lesson(stack, lesson)
    stack.line(
        state in {"new", "tried", "done"},
        f"{name}: the lesson is open before its run ({state})",
    )
    status, run = stack.lab(f"/api/lessons/{lesson}/runs", {"choice": right})
    if not stack.line(status == 202, f"{name}: the lesson starts ({status}: {run})"):
        return None
    stack.line(
        (run.get("prediction") or {}).get("choice") == right,
        f"{name}: the run holds the prediction from its start ({run.get('prediction')})",
    )
    record = wait_for(stack, run["id"], 360)
    failed = [c["fact"] for c in record.get("checks") or [] if not c["passed"]]
    stack.line(
        record.get("status") == "completed" and record.get("checks") and not failed,
        f"{name}: every check of the lesson passed ({record.get('status')}, "
        f"failed {failed}: {record.get('explanation')})",
    )
    stack.line(
        record.get("native_status") == native,
        f"{name}: the journal says {native} ({record.get('native_status')})",
    )
    problem = slo_line_problem(record, SLO, SLO_RESULTS)
    stack.line(
        problem is None,
        f"{name}: the verdict says what the run did to the SLO of the orders app "
        f"({problem or record['slo_check']['words']})",
    )
    recovery = record.get("recovery") or {}
    rto, rpo = recovery.get("rto_measured_s"), recovery.get("rpo_measured_s")
    print(f"     {name}: RTO {rto} s, RPO {rpo} s", flush=True)
    stack.line(
        within(rto, rto_range),
        f"{name}: the RTO is measured, {rto_range[0]} to {rto_range[1]} s ({rto})",
    )
    stack.line(
        within(rpo, rpo_range),
        f"{name}: the RPO is the data the run lost, "
        f"{rpo_range[0]} to {rpo_range[1]} s ({rpo})",
    )
    prediction = record.get("prediction") or {}
    stack.line(
        prediction.get("right") is True and bool(prediction.get("explain")),
        f"{name}: the prediction is judged right ({prediction.get('right')})",
    )
    stack.line(state_of_lesson(stack, lesson) == "done", f"{name}: the lesson is done")
    good, pair = pair_ready(stack)
    stack.line(good, f"{name}: after the run the orders app takes orders ({pair})")
    return record


def check_saved(stack, name, record, lesson=LESSON):
    """The run says it is saved, and Krönika holds it in the environment lab."""
    kronika = record.get("kronika") or {}
    url = kronika.get("url", "")
    run_id = url.rsplit("/", 1)[-1]
    stack.line(
        kronika.get("saved") is True
        and url.startswith(f"http://localhost:{stack.port}/experiments/"),
        f"{name}: the run says Saved in Krönika with a link ({kronika})",
    )
    status, detail = stack.ask(f"/api/experiments/{run_id}")
    experiment = detail.get("experiment") or {}
    stack.line(
        status == 200
        and experiment.get("target_environment") == "lab"
        and str(experiment.get("name", "")).startswith(f"lab dr {lesson} "),
        f"{name}: Krönika holds the run in the environment lab under a lab title "
        f"({status}, {experiment.get('name')}, {experiment.get('target_environment')})",
    )
    return run_id


def check_dr_page(stack, run_id, verdict="met"):
    """The DR page of Krönika lists the run as a DR test that recovered,
    with this verdict: met, or breached for a run that missed a target."""
    status, view = stack.ask("/api/dr?target=dr-orders&environment=lab")
    test = next(
        (item for item in view.get("tests", []) if item.get("evidence_id") == run_id),
        {},
    )
    stack.line(
        status == 200
        and test.get("verdict") == verdict
        and test.get("recovered") is True,
        f"the DR page of Krönika lists the run as a DR test, {verdict} ({test})",
    )


def cited_by(stack, lei, run_id):
    """The articles of the DORA view of `lei` whose evidence names the run."""
    _, view = stack.ask(f"/api/dora?lei={lei}")
    found = []
    for article in view.get("articles", []):
        key = article.get("article")
        _, doc = stack.ask(f"/api/dora/{key}?lei={lei}")
        if run_id in json.dumps(doc):
            found.append(key)
    return found


def check_evidence(stack, run_id):
    lab = cited_by(stack, LAB_LEI, run_id)
    stack.line(bool(lab), f"Tumult Learning Lab cites the run in DORA ({lab})")
    demo = cited_by(stack, DEMO_LEI, run_id)
    stack.line(not demo, f"Demo Firm does not cite the run ({demo})")


def lesson(stack):
    check_services(stack)
    check_shell(stack)
    record = run_lesson(stack, LESSON)
    if record is None:
        return
    run_id = check_saved(stack, LESSON, record)
    stack.keep_run("lesson", run_id)
    check_dr_page(stack, run_id)
    check_evidence(stack, run_id)


def reads_of(record):
    """The seconds of the first failed read and the first good read of the
    timeline of a run, and its steps by name."""
    rows = record.get("timeline") or []
    reads = {row["read"]: row["at_s"] for row in rows if "read" in row}
    steps = {row["step"]: row for row in rows if "step" in row}
    return reads, steps


def rto_rpo(stack):
    """Lesson 2: the RTO runs from the first failed read to the first good
    one, and the wait before the restore is inside it."""
    stack.open_lab()
    record = run_lesson(stack, "rto-rpo", "rto-rpo")
    if record is None:
        return
    reads, steps = reads_of(record)
    rto = (record.get("recovery") or {}).get("rto_measured_s")
    stack.line(
        set(reads) == {"down", "up"}
        and isinstance(rto, (int, float))
        and abs(reads["up"] - reads["down"] - rto) <= 0.15,
        f"rto-rpo: the RTO is the time between the two reads of the timeline "
        f"({reads}, RTO {rto})",
    )
    wait = steps.get("notice-the-loss") or {}
    end = wait.get("at_s", -1) + wait.get("took_s", 0)
    stack.line(
        wait.get("took_s", 0) >= 5.9
        and reads.get("down", end + 1) <= end <= reads.get("up", -1) + 0.1,
        f"rto-rpo: the wait of 6 s ends inside the RTO ({wait}, {reads})",
    )
    stack.line(
        not record.get("misses") and bool(record.get("auditor")),
        f"rto-rpo: no target missed, and the page says what an auditor reads "
        f"({record.get('misses')})",
    )
    run_id = check_saved(stack, "rto-rpo", record, "rto-rpo")
    stack.keep_run("rto-rpo", run_id)
    check_dr_page(stack, run_id)


def missed_target(stack):
    """Lesson 3: the run misses its RPO on purpose, the page says so in
    plain words, and the lesson is done."""
    stack.open_lab()
    record = run_lesson(stack, "missed-target", "missed-target")
    if record is None:
        return
    states = {row.get("id"): row.get("state") for row in record.get("objectives") or []}
    stack.line(
        states == {"rto": "met", "rpo": "breached"},
        f"missed-target: the RTO is met and the RPO breached ({states})",
    )
    misses = record.get("misses") or []
    stack.line(
        len(misses) == 1 and misses[0].startswith("RPO: the run lost "),
        f"missed-target: the page says the target the run missed ({misses})",
    )
    stack.line(
        "Art. 24(5)" in str(record.get("auditor")),
        f"missed-target: the page says what an auditor reads ({record.get('auditor')})",
    )
    run_id = check_saved(stack, "missed-target", record, "missed-target")
    stack.keep_run("missed-target", run_id)
    check_dr_page(stack, run_id, "breached")


def switch_lesson(stack, lesson, down_step):
    """Lessons 4 and 5: the primary role moves to the standby and the orders
    app writes to it; the lab resets the pair before and after the run, so
    the pair is a primary and a streaming standby again. `down_step` takes
    the primary down. The id of the run in Krönika, or ''."""
    stack.open_lab()
    record = run_lesson(stack, lesson, lesson)
    if record is None:
        return ""
    writes_to = next(
        (row for row in record.get("checks") or [] if row.get("fact") == WRITES_TO),
        {},
    )
    stack.line(
        writes_to.get("seen") == "lab-pg-standby:5432" and writes_to.get("passed"),
        f"{lesson}: after the switch the orders app wrote to the standby ({writes_to})",
    )
    hooks = [
        event["message"]
        for event in record.get("events") or []
        if event["message"].startswith(("Before the run: lab", "After the run: lab"))
    ]
    stack.line(
        hooks == PAIR_HOOKS,
        f"{lesson}: the lab reset the pair before and after the run ({hooks})",
    )
    reads, steps = reads_of(record)
    down = (steps.get(down_step) or {}).get("at_s")
    promote = (steps.get("promote-the-standby") or {}).get("at_s")
    stack.line(
        set(reads) == {"down", "up"}
        and down is not None
        and promote is not None
        and down <= reads["down"]
        and promote <= reads["up"],
        f"{lesson}: the RTO clock starts after {down_step} and stops after the "
        f"promote ({reads}, {down_step} at {down}, promote at {promote})",
    )
    good, pair = pair_ready(stack)
    stack.line(
        good,
        f"{lesson}: after the run the pair is a primary and a streaming standby "
        f"again, and the orders app writes to lab-pg-primary ({pair})",
    )
    run_id = check_saved(stack, lesson, record, lesson)
    stack.keep_run(lesson, run_id)
    check_dr_page(stack, run_id)
    return run_id


def switchover(stack):
    """Lesson 4: a planned switchover loses nothing, and a run with a
    promote counts as DORA evidence of Tumult Learning Lab."""
    run_id = switch_lesson(stack, "switchover", "stop-the-primary")
    if run_id:
        check_evidence(stack, run_id)


def failover(stack):
    """Lesson 5: a crash loses the writes the standby had not copied. Then
    Reset the lab leaves the pair a primary and a streaming standby."""
    switch_lesson(stack, "failover", "crash-the-primary")
    status, answer = stack.lab("/api/reset", {}, timeout=500)
    stack.line(
        status == 200
        and answer.get("reset")
        == ["lab-pg-standby", "lab-pg-primary", "lab-pg-standby"],
        f"failover: Reset the lab answers after the lesson ({status}: {answer})",
    )
    good, pair = pair_ready(stack)
    stack.line(
        good,
        "failover: after Reset the pair is a primary and a streaming standby, "
        f"and the orders app writes to the primary ({pair})",
    )


def drill_restore(stack):
    """Restore the last backup into the check database through the lab;
    the drill the lab answers, or None."""
    status, drill = stack.lab("/api/drill/restore", {}, timeout=200)
    restore = drill.get("restore") or {}
    stack.line(
        status == 200
        and drill.get("step") == "record"
        and drill.get("database") == "orders_check"
        and restore.get("orders", 0) > 0,
        f"drill: the lab restored the last backup into orders_check and counted "
        f"{restore.get('orders')} orders ({status}: {drill.get('detail')})",
    )
    stack.line(
        restore.get("met") is True and within(restore.get("rto_s"), (0, 30)),
        f"drill: the restore and the count took {restore.get('rto_s')} s, inside "
        "the planned RTO of 30 s",
    )
    good, pair = pair_ready(stack)
    stack.line(
        good,
        f"drill: the orders app still writes to the primary, its database as it was ({pair})",
    )
    return drill if status == 200 else None


def drill_verified(stack, record_id):
    """The reviewer verifies the record in Krönika, never the lab; the lab
    then shows it verified, sealed and on the DR page."""
    learner = stack.token_of("learner")
    status, _ = stack.request(
        f"{stack.kronika}/api/manual/experiments/{record_id}/verify", {}, token=learner
    )
    stack.line(
        bool(learner) and status in (403, 422),
        f"drill: Krönika refuses a sign-off by learner, who entered the record ({status})",
    )
    reviewer = stack.token_of("reviewer")
    status, signed = stack.request(
        f"{stack.kronika}/api/manual/experiments/{record_id}/verify",
        {"note": "Checked the times and the count."},
        token=reviewer,
    )
    stack.line(
        bool(reviewer) and status == 200 and signed.get("status") == "verified",
        f"drill: reviewer verifies the record in Krönika ({status}: {signed})",
    )
    _, audit = stack.ask(f"/api/manual/experiments/{record_id}/audit/verify")
    stack.line(
        audit.get("ok") is True,
        f"drill: the seal and the audit trail of the record check out ({audit})",
    )
    deadline = time.monotonic() + 60
    record = {}
    while time.monotonic() < deadline:
        _, drill = stack.lab("/api/drill")
        record = drill.get("record") or {}
        if record.get("sealed") and record.get("listed"):
            break
        time.sleep(2)
    stack.line(
        drill.get("step") == "answer"
        and record.get("status") == "verified"
        and record.get("reviewed_by") == "reviewer"
        and record.get("sealed") is True
        and record.get("listed") is True,
        f"drill: the lab shows the record verified by reviewer, sealed and on the "
        f"DR page ({record})",
    )


def drill_counted(stack, record_id):
    """Krönika counts the verified record: the DR page lists it, and the row
    Art. 12(2) of Lab orders of Tumult Learning Lab cites it."""
    _, view = stack.ask("/api/dr?target=dr-orders&environment=lab")
    test = next(
        (t for t in view.get("tests", []) if t.get("evidence_id") == record_id), {}
    )
    stack.line(
        test.get("origin") == "manual" and test.get("reviewer") == "reviewer",
        f"drill: the DR page of Krönika lists the record as a manual DR test ({test})",
    )
    deadline = time.monotonic() + 60
    evidence = []
    while time.monotonic() < deadline:
        _, doc = stack.ask(f"/api/dora/12?lei={LAB_LEI}")
        row = next(
            (r for r in doc.get("requirements", []) if r.get("id") == "dora.art12.2"),
            {},
        )
        cell = next(
            (e for e in row.get("entities", []) if e.get("entity_id") == "lab-0002"),
            {},
        )
        evidence = [
            e for e in cell.get("evidence") or [] if e.get("evidence_id") == record_id
        ]
        if evidence:
            break
        time.sleep(3)
    stack.line(
        len(evidence) == 1
        and evidence[0].get("source") == "manual"
        and evidence[0].get("exercise_type") == "restore",
        f"drill: DORA Art. 12(2) of Lab orders, Tumult Learning Lab, counts the "
        f"record ({evidence})",
    )
    demo = cited_by(stack, DEMO_LEI, record_id)
    stack.line(not demo, f"drill: Demo Firm does not cite the record ({demo})")


def drill(stack):
    """Lesson 6: restore by hand, record as learner, the reviewer verifies in
    Krönika, the record counts, and the questions open."""
    stack.open_lab()
    state = state_of_lesson(stack, DRILL)
    stack.line(
        state in {"new", "tried", "done"},
        f"drill: the lesson is open after the failover ({state})",
    )
    if drill_restore(stack) is None:
        return
    status, drill = stack.lab("/api/drill/record", DRILL_FORM)
    record = drill.get("record") or {}
    record_id = record.get("id", "")
    stack.line(
        status == 200
        and drill.get("step") == "review"
        and record.get("status") == "submitted",
        f"drill: the lab entered the record and submitted it ({status}: "
        f"{drill.get('detail') or record})",
    )
    if not record_id:
        return
    stack.keep_record("drill", record_id)
    _, detail = stack.ask(f"/api/manual/experiments/{record_id}")
    entered = detail.get("experiment") or {}
    stack.line(
        entered.get("entered_by") == "learner"
        and entered.get("target_environment") == "lab"
        and entered.get("exercise_type") == "restore"
        and entered.get("target_system") == "dr-orders",
        "drill: Krönika holds a restore of dr-orders in the environment lab, "
        f"entered by learner ({ {k: entered.get(k) for k in ('entered_by', 'target_environment', 'exercise_type', 'status')} })",
    )
    drill_verified(stack, record_id)
    drill_counted(stack, record_id)
    status, answered = stack.lab(
        f"/api/lessons/{DRILL}/answers", {"answers": DRILL_ANSWERS}
    )
    stack.line(
        status == 200 and answered.get("done") is True,
        f"drill: the right answers finish the lesson ({status}: {answered})",
    )
    stack.line(state_of_lesson(stack, DRILL) == "done", "drill: the lesson is done")


def auditor_plan(stack):
    """Plan the fix of the missed target through the lab, unless the plan
    the browser part made is there; the id of the plan in Krönika, or ''."""
    status, view = stack.lab("/api/plan")
    missed = view.get("missed") or {}
    stack.line(
        missed.get("lesson") == "missed-target"
        and str((missed.get("misses") or [""])[0]).startswith("RPO: the run lost ")
        and str(missed.get("url")).startswith(
            f"http://localhost:{stack.port}/experiments/"
        ),
        f"auditor: the lesson names the run that missed its RPO, with its link ({missed})",
    )
    if (view.get("plan") or {}).get("status") != "planned":
        status, view = stack.lab("/api/plan", {"due_in_days": PLAN_DAYS})
    plan = view.get("plan") or {}
    stack.line(
        status == 200
        and view.get("step") == "answer"
        and plan.get("status") == "planned"
        and plan.get("listed") is True
        and "Art. 24(5)" in str(view.get("auditor")),
        f"auditor: the lab planned the fix in Krönika, and the DR page shows it "
        f"({status}: {view.get('detail') or plan})",
    )
    plan_id = plan.get("id", "")
    if not plan_id:
        return ""
    stack.keep_plan("fix", plan_id)
    _, detail = stack.ask(f"/api/manual/plans/{plan_id}")
    stored = detail.get("plan") or {}
    due = stored.get("due_at_ns", 0) - time.time_ns()
    stack.line(
        stored.get("created_by") == "learner"
        and stored.get("owner") == "learner"
        and stored.get("exercise_type") == "restore"
        and stored.get("target_system") == "dr-orders"
        and stored.get("target_environment") == "lab"
        and stored.get("function_id") == "lab-0002"
        and stored.get("status") == "planned"
        and (PLAN_DAYS - 1) * DAY_NS < due <= PLAN_DAYS * DAY_NS,
        "auditor: Krönika holds a planned restore of dr-orders for Lab orders, "
        f"made and owned by learner, due in {PLAN_DAYS} days "
        f"({ {k: stored.get(k) for k in ('created_by', 'owner', 'exercise_type', 'status')} })",
    )
    return plan_id


def auditor_dr_page(stack, plan_id):
    """The answers the DR page gives: the run of A missed target is the one
    breached test, the drill is a manual test with reviewer, and the plan
    covers the orders app."""
    runs, records = stack.runs(), stack.records()
    _, view = stack.ask("/api/dr?target=dr-orders&environment=lab")
    tests = view.get("tests", [])
    breached = {t.get("evidence_id") for t in tests if t.get("verdict") == "breached"}
    stack.line(
        runs.get("missed-target") in breached
        and all(
            str(t.get("experiment_name")).startswith("lab dr missed-target ")
            for t in tests
            if t.get("verdict") == "breached"
        ),
        f"auditor: the DR page shows the run of A missed target as the test that "
        f"missed a target ({breached})",
    )
    drill = next((t for t in tests if t.get("evidence_id") == records.get("drill")), {})
    stack.line(
        drill.get("origin") == "manual" and drill.get("reviewer") == "reviewer",
        f"auditor: the DR page shows the drill as manual, verified by reviewer ({drill})",
    )
    target = next(
        (t for t in view.get("targets", []) if t.get("system") == "dr-orders"), {}
    )
    stack.line(
        (target.get("plan") or {}).get("id") == plan_id
        and target.get("interval_source") == "plan",
        f"auditor: the due register shows the plan covering the orders app ({target})",
    )


def cell_of(stack, article, row_id, function="lab-0002"):
    """The cell of `function` in the row `row_id` of the DORA view of the lab."""
    _, doc = stack.ask(f"/api/dora/{article}?lei={LAB_LEI}")
    row = next((r for r in doc.get("requirements", []) if r.get("id") == row_id), {})
    return next(
        (e for e in row.get("entities", []) if e.get("entity_id") == function), {}
    )


def auditor_dora(stack):
    """The answers the DORA view of Tumult Learning Lab gives."""
    missed = stack.runs().get("missed-target")
    held = {
        function: [
            e.get("evidence_id")
            for e in cell_of(stack, "11", "dora.art11.6.a", function).get("evidence")
            or []
        ]
        for function in ("lab-0001", "lab-0002", "lab-0003")
    }
    stack.line(
        missed in held["lab-0002"]
        and missed not in held["lab-0001"] + held["lab-0003"],
        f"auditor: Art. 11(6)(a) holds the lesson runs under Lab orders ({held})",
    )
    evidence = cell_of(stack, "12", "dora.art12.2").get("evidence") or []
    counted = {e.get("evidence_id"): (e.get("outcome"), e.get("v")) for e in evidence}
    stack.line(
        counted.get(missed) == ("failed", 0.5)
        and counted.get(stack.runs().get("lesson")) == ("passed", 1.0),
        "auditor: Art. 12(2) counts the run of A missed target as failed at 50 % "
        f"and a run that passed at 100 % ({counted.get(missed)})",
    )
    cell = cell_of(stack, "24", "dora.art24.5")
    stack.line(
        cell.get("v") == 0
        and str(cell.get("reason")).startswith("open finding: lab dr missed-target "),
        f"auditor: Art. 24(5) holds Lab orders at 0 with an open finding ({cell.get('reason')})",
    )


def auditor(stack):
    """Lesson 7: plan the fix of the missed target as learner, check each
    answer of the lesson against Krönika, then answer."""
    stack.open_lab()
    state = state_of_lesson(stack, AUDITOR)
    stack.line(
        state in {"new", "tried", "done"},
        f"auditor: the lesson is open after the drill by hand ({state})",
    )
    plan_id = auditor_plan(stack)
    if not plan_id:
        return
    auditor_dr_page(stack, plan_id)
    auditor_dora(stack)
    status, answered = stack.lab(
        f"/api/lessons/{AUDITOR}/answers", {"answers": stack.answers_of(AUDITOR)}
    )
    stack.line(
        status == 200 and answered.get("done") is True,
        f"auditor: the right answers finish the lesson ({status}: {answered})",
    )
    stack.line(state_of_lesson(stack, AUDITOR) == "done", "auditor: the lesson is done")


def reset(stack):
    """A failover by hand, then Reset the lab through the shell."""
    stack.open_lab()
    done = stack.run("exec", "-T", "labs", "python", "-", stdin=FAILOVER, timeout=180)
    said = done.stdout.split()
    stack.line(
        done.returncode == 0 and said[:2] == ["stopped", "t"],
        f"a failover by hand: the primary crashed and the standby was promoted "
        f"({said}, {done.stderr.strip()[-200:]})",
    )
    deadline = time.monotonic() + 60
    pair = {}
    while time.monotonic() < deadline:
        _, pair = stack.lab("/api/pair")
        if (pair.get("standby") or {}).get("takes_writes") is True:
            break
        time.sleep(2)
    stack.line(
        (pair.get("standby") or {}).get("takes_writes") is True
        and (pair.get("primary") or {}).get("state") == "stopped",
        f"the lab shows the standby taking writes and the primary stopped ({pair})",
    )
    status, answer = stack.lab("/api/reset", {}, timeout=500)
    stack.line(
        status == 200
        and answer.get("reset")
        == ["lab-pg-standby", "lab-pg-primary", "lab-pg-standby"],
        f"Reset the lab answers ({status}: {answer})",
    )
    good, pair = pair_ready(stack)
    stack.line(
        good,
        "after Reset the pair is a primary and a streaming standby again, and the "
        f"orders app writes to the primary ({pair})",
    )


def stop(stack):
    """Stop the lesson part way; the orders app takes orders again, and the
    lesson runs and passes once more."""
    stack.open_lab()
    status, run = stack.lab(f"/api/lessons/{LESSON}/runs", {"choice": RIGHT})
    if not stack.line(status == 202, f"stop: the lesson starts ({status}: {run})"):
        return
    deadline = time.monotonic() + 60
    record = run
    while time.monotonic() < deadline and record.get("phase") != "run":
        time.sleep(0.5)
        _, record = stack.lab(f"/api/runs/{run['id']}")
    time.sleep(STOP_AFTER_S)
    _, stopped = stack.lab(f"/api/runs/{run['id']}/stop", {}, timeout=240)
    stack.line(
        stopped.get("status") == "stopped",
        f"stop: the run stopped {STOP_AFTER_S:g} s into Tumult ({stopped.get('status')}: "
        f"{stopped.get('explanation')})",
    )
    after = [
        event["message"]
        for event in stopped.get("events", [])
        if event["message"].startswith("After the run")
    ]
    print(f"     stop: {after}", flush=True)
    stack.line(
        any("orders database" in message for message in after),
        f"stop: the lab checked the orders database after the stop ({after})",
    )
    good, pair = pair_ready(stack, wait=60)
    stack.line(good, f"stop: the orders app takes orders within 60 s ({pair})")
    record = run_lesson(stack, "again")
    if record is not None:
        stack.keep_run("again", check_saved(stack, "again", record))


def after_reset(stack):
    """make lab-reset LAB=dr ran: the pair is up again and Krönika keeps the
    runs, the record and the plan."""
    check_services(stack, wait=240)
    stack.open_lab()
    good, pair = pair_ready(stack, wait=120)
    stack.line(
        good, f"after make lab-reset the pair and the orders app are ready ({pair})"
    )
    for name, run_id in stack.runs().items():
        status, _ = stack.ask(f"/api/experiments/{run_id}")
        stack.line(
            status == 200,
            f"after make lab-reset Krönika keeps the run {name} ({status})",
        )
    for name, record_id in stack.records().items():
        status, detail = stack.ask(f"/api/manual/experiments/{record_id}")
        verified = (detail.get("experiment") or {}).get("status")
        stack.line(
            status == 200 and verified == "verified",
            f"after make lab-reset Krönika keeps the record of the {name}, "
            f"{verified} ({status})",
        )
    for name, plan_id in stack.plans().items():
        status, detail = stack.ask(f"/api/manual/plans/{plan_id}")
        planned = (detail.get("plan") or {}).get("status")
        stack.line(
            status == 200 and planned == "planned",
            f"after make lab-reset Krönika keeps the plan of the {name}, "
            f"{planned} ({status})",
        )


STAGES = {
    "lesson": lesson,
    "rto-rpo": rto_rpo,
    "missed-target": missed_target,
    "switchover": switchover,
    "failover": failover,
    "drill": drill,
    "auditor": auditor,
    "reset": reset,
    "stop": stop,
    "after-reset": after_reset,
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", choices=sorted(STAGES))
    parser.add_argument("--clone", required=True)
    options = parser.parse_args()
    stack = Stack(options.clone)
    STAGES[options.stage](stack)
    sys.exit(1 if stack.failed else 0)


if __name__ == "__main__":
    main()
