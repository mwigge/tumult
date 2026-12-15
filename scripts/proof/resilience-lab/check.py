#!/usr/bin/env python3
"""The checks of scripts/proof/resilience-lab/proof.sh against the running
compose project tumult-demo: the resilience lab runs its lesson Payday
failover in the labs shell, the shop calls the orders app only during the
run, the RTO and the RPO are judged, the windows of the load cover the
outage, the words of the SLO and RTS 2024/1772 readout match the numbers,
the run lands in Krönika under Tumult Learning Lab with its SLO budget, and
after it the performance lab and the DR lab run their first lesson on the
targets the run put back. Reset puts back a shop and a pair left broken by
hand, a stopped run leaves them put back, and make lab-reset
LAB=resilience keeps the runs of Krönika.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there. The stages keep the ids of their runs in Krönika in the
copy, so a later stage can ask for them.

    python3 scripts/proof/resilience-lab/check.py STAGE --clone PATH

STAGE is lesson, other-labs, reset, stop or after-reset.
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

# The readout of the lab says its numbers in words with duration_words: the
# proof checks the words against the numbers the same way.
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "resilience-lab"))

from reslab.readout import duration_words  # noqa: E402

PROJECT = "tumult-demo"
SHELL = "http://127.0.0.1:8088"
DEMO_LEI = "529900T8BM49AURSDO55"
LAB_LEI = "TMLT00LEARNLAB000165"
FILES = ("demo", "kronika", "labs")
LESSON = "payday-failover"
RIGHT = 1
SLO = "lab-checkout-availability"
WRITES_TO = "step.orders-app-writes-to-the-standby"
# The hooks of the lesson, in order: the pair reset and the shop calling
# the orders app before the run; the shop alone and the pair reset after it.
PAIR = (
    ("lab-pg-standby", "/stop"),
    ("lab-pg-primary", "/start"),
    ("lab-pg-standby", "/reset"),
)
HOOKS = (
    [
        f"Before the run: {target} answered {call} with HTTP 200."
        for target, call in PAIR
    ]
    + ["Before the run: shop answered /admin/build with HTTP 202."]
    + ["After the run: shop answered /admin/build with HTTP 202."]
    + [
        f"After the run: {target} answered {call} with HTTP 200."
        for target, call in PAIR
    ]
)
WANTED = {
    "tumultd": "healthy",
    "lab-setup": "exited 0",
    "dr-setup": "exited 0",
    "labs": "healthy",
    "shop": "healthy",
    "lab-pg-primary": "healthy",
    "lab-pg-standby": "healthy",
    "dr-orders": "healthy",
}
RUNS_FILE = ".resilience-proof-runs.json"
STOP_AFTER_S = float(os.environ.get("RESILIENCE_STOP_AFTER_S", "20"))
# A shop and a pair left broken by hand, from inside the labs container,
# which holds the control token and the password of the superuser: the shop
# calls the orders app, the primary crashes and the standby is promoted.
# Nothing of it is printed but the states.
BREAK = """
import json, os, subprocess, urllib.request
token = open("/control/token").read().strip()
def call(url, body):
    request = urllib.request.Request(
        url, data=json.dumps(body).encode(),
        headers={"Authorization": "Bearer " + token, "Content-Type": "application/json"},
    )
    return json.load(urllib.request.urlopen(request, timeout=60))
print(call("http://shop:5000/admin/build", {"build": "1.0.0", "downstream": True})["downstream"])
print(call("http://lab-pg-primary:8008/stop", {"mode": "kill"})["state"])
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
        self.openers = {}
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

    def lab(self, path, body=None, timeout=30, lab="resilience"):
        """A request to a lab of the shell as a browser on this machine sends
        it: with the session of the lab, and the origin of the shell."""
        if lab not in self.openers:
            self.openers[lab] = urllib.request.build_opener(
                urllib.request.ProxyHandler({}),
                urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()),
            )
            self.request(f"{SHELL}/{lab}/api/status", opener=self.openers[lab])
        origin = SHELL if body is not None else None
        return self.request(
            f"{SHELL}/{lab}{path}",
            body,
            opener=self.openers[lab],
            origin=origin,
            timeout=timeout,
        )

    def runs(self):
        path = self.path / RUNS_FILE
        return json.loads(path.read_text()) if path.exists() else {}

    def keep_run(self, name, run_id):
        runs = self.runs() | {name: run_id}
        (self.path / RUNS_FILE).write_text(json.dumps(runs))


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


def targets_back(stack, wait=90):
    """Wait until the shop works alone, the primary takes writes, the standby
    streams and the orders app writes to the primary; the last answer."""
    deadline = time.monotonic() + wait
    while True:
        _, targets = stack.lab("/api/targets")
        shop = targets.get("shop") or {}
        primary = targets.get("primary") or {}
        standby = targets.get("standby") or {}
        orders = targets.get("orders") or {}
        good = (
            shop.get("answers") is True
            and shop.get("calls_orders") is False
            and primary.get("takes_writes") is True
            and standby.get("replication") == "streaming"
            and standby.get("takes_writes") is False
            and orders.get("takes_orders") is True
            and str(orders.get("server", "")).startswith("lab-pg-primary:")
        )
        if good or time.monotonic() >= deadline:
            return good, targets
        time.sleep(2)


def check_shell(stack):
    status, labs = stack.request(SHELL + "/api/labs")
    paths = [lab.get("path") for lab in labs.get("labs", [])]
    stack.line(
        status == 200 and "resilience/" in paths,
        f"the labs shell lists the resilience lab at /resilience/ ({paths})",
    )
    status, page = stack.request(SHELL + "/resilience/")
    stack.line(
        status == 200 and "Resilience Lab" in page.get("text", ""),
        f"the shell serves the page of the lab at /resilience/ ({status})",
    )
    _, health = stack.lab("/api/status")
    stack.line(
        health.get("engine", {}).get("available") is True
        and health.get("target") == {"healthy": True},
        f"the lab has Tumult and its targets ready ({health})",
    )
    good, targets = targets_back(stack)
    stack.line(
        good,
        "the shop works alone, the primary takes writes, the standby streams and "
        f"the orders app writes to the primary ({targets})",
    )
    _, plan = stack.lab("/api/reset")
    stack.line(
        plan.get("calls") == 4 and plan.get("hard") == "make lab-reset LAB=resilience",
        f"Reset of the resilience lab makes four calls ({plan})",
    )


def wait_for(stack, run_id, timeout_s, lab="resilience"):
    deadline = time.monotonic() + timeout_s
    record = {}
    while time.monotonic() < deadline:
        _, record = stack.lab(f"/api/runs/{run_id}", lab=lab)
        if record.get("finished_at"):
            break
        time.sleep(2)
    return record


def check_numbers(stack, record):
    """The RTO, the RPO, the windows and the readout of a finished run."""
    recovery = record.get("recovery") or {}
    rto, rpo = recovery.get("rto_measured_s"), recovery.get("rpo_measured_s")
    print(f"     payday: RTO {rto} s, RPO {rpo} s", flush=True)
    states = {row.get("id"): row.get("state") for row in record.get("objectives") or []}
    stack.line(
        states == {"rto": "met", "rpo": "met", "back-to-normal": "met"},
        f"payday: the RTO, the RPO and back-to-normal are judged met ({states})",
    )
    stack.line(
        isinstance(rto, (int, float)) and 1 <= rto <= 30,
        f"payday: the RTO is the outage the checkouts saw, 1 to 30 s ({rto})",
    )
    stack.line(
        isinstance(rpo, (int, float)) and 0 <= rpo <= 5,
        f"payday: the RPO is judged, 0 to 5 s ({rpo})",
    )
    windows = record.get("windows") or []
    hit = [window for window in windows if window.get("in_outage")]
    failed = [window for window in hit if (window.get("error_rate") or 0) > 0]
    # A checkout may fail up to a probe interval before the first probe that
    # sees it, so the window next to the outage on each side may have some.
    places = [place for place, window in enumerate(windows) if window.get("in_outage")]
    near = range(places[0] - 1, places[-1] + 2) if places else range(0)
    calm = [window for place, window in enumerate(windows) if place not in near]
    stack.line(
        len(windows) >= 28 and len(failed) >= 2 and not windows[0].get("in_outage"),
        f"payday: the windows show the outage ({len(windows)} windows, "
        f"{len(hit)} saw it, {len(failed)} with failed checkouts)",
    )
    stack.line(
        all((window.get("error_rate") or 0) < 0.05 for window in calm),
        "payday: the windows away from the outage have no failed checkouts to "
        f"speak of ({[window.get('error_rate') for window in calm]})",
    )
    slo = record.get("slo") or {}
    rts = slo.get("rts") or {}
    print(f"     payday: {slo.get('budget_words')} {slo.get('rts_words')}", flush=True)
    stack.line(
        slo.get("id") == SLO
        and isinstance(slo.get("budget_burned_pct"), (int, float))
        and 0 < slo["budget_burned_pct"] < 1
        and rts.get("met") is False,
        f"payday: the outage cost under 1 % of the budget and does not cross the "
        f"duration threshold ({slo.get('budget_burned_pct')} %, met {rts.get('met')})",
    )
    words = duration_words
    expected = [
        f"{slo.get('budget_burned_pct', 0):.2f} %",
        f"{words(slo.get('downtime_seen_s') or 0)} of the 216 minutes",
        f"would last {words(rts.get('projected_downtime_s') or 0)}",
        f"fires after {words(rts.get('time_to_detect_s') or 0)}",
        f"works again after {words(rts.get('time_to_recover_s') or 0)}",
    ]
    said = f"{slo.get('budget_words')} {slo.get('rts_words')}"
    missing = [text for text in expected if text not in said]
    stack.line(
        not missing and "does not cross the duration threshold" in said,
        f"payday: the words of the readout match its numbers (missing {missing})",
    )


def check_saved(stack, record):
    """The run says it is saved, and Krönika holds it in the environment lab
    with its SLO budget."""
    kronika = record.get("kronika") or {}
    url = kronika.get("url", "")
    run_id = url.rsplit("/", 1)[-1]
    stack.line(
        kronika.get("saved") is True
        and url.startswith(f"http://localhost:{stack.port}/experiments/"),
        f"payday: the run says Saved in Krönika with a link ({kronika})",
    )
    status, detail = stack.ask(f"/api/experiments/{run_id}")
    experiment = detail.get("experiment") or {}
    stack.line(
        status == 200
        and experiment.get("target_environment") == "lab"
        and str(experiment.get("name", "")).startswith("lab resilience payday"),
        f"payday: Krönika holds the run in the environment lab under a lab title "
        f"({status}, {experiment.get('name')}, {experiment.get('target_environment')})",
    )
    slos = (detail.get("evidence") or {}).get("slos") or []
    budget = (record.get("slo") or {}).get("budget_burned_pct")
    kept = slos[0] if slos else {}
    stack.line(
        kept.get("slo_id") == SLO
        and isinstance(kept.get("budget_burned"), (int, float))
        and isinstance(budget, (int, float))
        and abs(kept["budget_burned"] * 100 - budget) < 1e-6,
        f"payday: Krönika keeps what the run cost the SLO ({kept})",
    )
    return run_id


def check_dr_page(stack, run_id):
    status, view = stack.ask("/api/dr?target=shop&environment=lab")
    test = next(
        (item for item in view.get("tests", []) if item.get("evidence_id") == run_id),
        {},
    )
    stack.line(
        status == 200
        and test.get("verdict") == "met"
        and test.get("recovered") is True,
        f"payday: the DR page of the shop lists the run as a DR test, met ({test})",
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


def run_lesson(stack, name):
    """Predict and run the lesson through the shell; its finished record."""
    status, run = stack.lab(f"/api/lessons/{LESSON}/runs", {"choice": RIGHT})
    if not stack.line(status == 202, f"{name}: the lesson starts ({status}: {run})"):
        return None
    stack.line(
        (run.get("prediction") or {}).get("choice") == RIGHT,
        f"{name}: the run holds the prediction from its start ({run.get('prediction')})",
    )
    # While the run goes on, the shop calls the orders app.
    deadline = time.monotonic() + 120
    calls = False
    while time.monotonic() < deadline and not calls:
        _, targets = stack.lab("/api/targets")
        calls = (targets.get("shop") or {}).get("calls_orders") is True
        time.sleep(1)
    stack.line(calls, f"{name}: during the run the shop calls the orders app")
    record = wait_for(stack, run["id"], 400)
    failed = [c["fact"] for c in record.get("checks") or [] if not c["passed"]]
    stack.line(
        record.get("status") == "completed" and record.get("checks") and not failed,
        f"{name}: every check of the lesson passed ({record.get('status')}, "
        f"failed {failed}: {record.get('explanation')})",
    )
    stack.line(
        record.get("native_status") == "completed",
        f"{name}: the journal says completed ({record.get('native_status')})",
    )
    writes_to = next(
        (row for row in record.get("checks") or [] if row.get("fact") == WRITES_TO), {}
    )
    stack.line(
        writes_to.get("seen") == "lab-pg-standby:5432",
        f"{name}: after the failover the orders app wrote to the standby ({writes_to})",
    )
    hooks = [
        event["message"]
        for event in record.get("events") or []
        if event["message"].startswith(("Before the run: ", "After the run: "))
        and "answered" in event["message"]
    ]
    stack.line(
        hooks == HOOKS,
        f"{name}: the lab reset the pair and switched the shop before and after "
        f"the run ({hooks})",
    )
    prediction = record.get("prediction") or {}
    stack.line(
        prediction.get("right") is True and bool(prediction.get("explain")),
        f"{name}: the prediction is judged right ({prediction.get('right')})",
    )
    good, targets = targets_back(stack)
    stack.line(
        good,
        f"{name}: after the run the shop works alone and the pair is a primary "
        f"and a streaming standby ({targets})",
    )
    return record


def lesson(stack):
    check_services(stack)
    check_shell(stack)
    record = run_lesson(stack, "payday")
    if record is None:
        return
    check_numbers(stack, record)
    _, lessons = stack.lab("/api/lessons")
    states = [item["state"] for item in lessons.get("lessons", [])]
    stack.line(states == ["done"], f"payday: the lesson is done ({states})")
    run_id = check_saved(stack, record)
    stack.keep_run("lesson", run_id)
    check_dr_page(stack, run_id)
    check_evidence(stack, run_id)


def first_lesson_of(stack, lab, lesson_id, choice, wait=400):
    """Run the first lesson of another lab of the shell; its finished record."""
    status, run = stack.lab(
        f"/api/lessons/{lesson_id}/runs", {"choice": choice}, lab=lab
    )
    if not stack.line(status == 202, f"{lab}: {lesson_id} starts ({status}: {run})"):
        return {}
    return wait_for(stack, run["id"], wait, lab=lab)


def other_labs(stack):
    """After a resilience run, the performance lab finds the shop alone and
    the DR lab finds lab-pg-primary as the primary: their first lessons pass."""
    perf = first_lesson_of(stack, "perf", "baseline", 1)
    load = perf.get("load") or {}
    stack.line(
        perf.get("status") == "completed"
        and (load.get("error_rate") == 0)
        and isinstance(load.get("p95_ms"), (int, float))
        and load["p95_ms"] < 50,
        f"perf: Measure a baseline passes on the shop alone ({perf.get('status')}, "
        f"p95 {load.get('p95_ms')}, errors {load.get('error_rate')}: "
        f"{perf.get('explanation')})",
    )
    dr = first_lesson_of(stack, "dr", "backup-restore", 1)
    stack.line(
        dr.get("status") == "completed",
        f"dr: Back up and restore passes on the pair the resilience run put back "
        f"({dr.get('status')}: {dr.get('explanation')})",
    )


def reset(stack):
    """A shop and a pair broken by hand, then Reset the lab through the shell."""
    done = stack.run("exec", "-T", "labs", "python", "-", stdin=BREAK, timeout=180)
    said = done.stdout.split()
    stack.line(
        done.returncode == 0 and said[:3] == ["on", "stopped", "t"],
        f"broken by hand: the shop calls the orders app, the primary crashed and "
        f"the standby was promoted ({said}, {done.stderr.strip()[-200:]})",
    )
    deadline = time.monotonic() + 60
    targets = {}
    while time.monotonic() < deadline:
        _, targets = stack.lab("/api/targets")
        # The shop starts again on its new build: wait for it too.
        if (targets.get("standby") or {}).get("takes_writes") is True and (
            targets.get("shop") or {}
        ).get("calls_orders") is True:
            break
        time.sleep(2)
    stack.line(
        (targets.get("standby") or {}).get("takes_writes") is True
        and (targets.get("shop") or {}).get("calls_orders") is True,
        f"the lab shows the standby taking writes and the shop calling the "
        f"orders app ({targets})",
    )
    status, answer = stack.lab("/api/reset", {}, timeout=240)
    stack.line(
        status == 200
        and answer.get("reset")
        == ["shop", "lab-pg-standby", "lab-pg-primary", "lab-pg-standby"],
        f"Reset the lab answers ({status}: {answer})",
    )
    good, targets = targets_back(stack)
    stack.line(
        good,
        "after Reset the shop works alone and the pair is a primary and a "
        f"streaming standby ({targets})",
    )


def stop(stack):
    """Stop the lesson part way, in the outage; the targets come back, and
    the lesson runs and passes once more."""
    status, run = stack.lab(f"/api/lessons/{LESSON}/runs", {"choice": RIGHT})
    if not stack.line(status == 202, f"stop: the lesson starts ({status}: {run})"):
        return
    deadline = time.monotonic() + 120
    record = run
    while time.monotonic() < deadline and record.get("phase") != "run":
        time.sleep(0.5)
        _, record = stack.lab(f"/api/runs/{run['id']}")
    time.sleep(STOP_AFTER_S)
    _, stopped = stack.lab(f"/api/runs/{run['id']}/stop", {}, timeout=300)
    stack.line(
        stopped.get("status") == "stopped",
        f"stop: the run stopped {STOP_AFTER_S:g} s into Tumult "
        f"({stopped.get('status')}: {stopped.get('explanation')})",
    )
    good, targets = targets_back(stack)
    stack.line(
        good,
        f"stop: the shop works alone and the pair is back within 90 s ({targets})",
    )
    record = run_lesson(stack, "again")
    if record is not None:
        stack.keep_run("again", check_saved(stack, record))


def after_reset(stack):
    """make lab-reset LAB=resilience ran: the targets it uses are up again and
    Krönika keeps the runs."""
    check_services(stack, wait=240)
    good, targets = targets_back(stack, wait=120)
    stack.line(
        good, f"after make lab-reset the shop and the pair are ready ({targets})"
    )
    for name, run_id in stack.runs().items():
        status, _ = stack.ask(f"/api/experiments/{run_id}")
        stack.line(
            status == 200,
            f"after make lab-reset Krönika keeps the run {name} ({status})",
        )


STAGES = {
    "lesson": lesson,
    "other-labs": other_labs,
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
