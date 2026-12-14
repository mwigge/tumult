#!/usr/bin/env python3
"""The checks of scripts/proof/resilience-lab/proof.sh against the running
compose project tumult-demo: the resilience lab runs its lesson Payday
failover in the labs shell, the shop calls the orders app only during the
run, the RTO and the RPO are judged, the windows of the load cover the
outage, the words of the SLO and RTS 2024/1772 readout match the numbers,
the run lands in Krönika under Tumult Learning Lab with its SLO budget.
Then A slow third party and A timeout and a fallback: the shop pays at the
teaching API of the chaos lab while it is slow, the p95 breaks its promise
on build 1.0.0 and stays near the baseline on build 1.5.0, no checkout
fails, and the runs land in Krönika. After them the performance lab, the
DR lab and the chaos lab run their first lesson on the targets the runs put
back. Reset puts back a shop, a pair and a payment provider left broken by
hand, a stopped run leaves them put back, and make lab-reset
LAB=resilience keeps the runs of Krönika.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there. The stages keep the ids of their runs in Krönika in the
copy, so a later stage can ask for them.

    python3 scripts/proof/resilience-lab/check.py STAGE --clone PATH

STAGE is lesson, slow-third-party, other-labs, reset, stop or after-reset.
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
    "chaos-setup": "exited 0",
    "labs": "healthy",
    "shop": "healthy",
    "lab-pg-primary": "healthy",
    "lab-pg-standby": "healthy",
    "dr-orders": "healthy",
    "chaos-target": "healthy",
}
# The lessons of a slow payment provider: the place of the right answer,
# the build of the shop, and what the step how-the-shop-paid says.
SLOW_LESSONS = (
    ("slow-third-party", 1, "1.0.0", "waited"),
    ("timeout-and-fallback", 2, "1.5.0", "fallback"),
)
PAID = "step.how-the-shop-paid"
# Their hooks, in order: the fault of the provider ended and the shop paying
# there before the run; the shop alone and the fault ended after it.
SLOW_HOOKS = [
    "Before the run: chaos-target answered /reset with HTTP 200.",
    "Before the run: shop answered /admin/build with HTTP 202.",
    "After the run: shop answered /admin/build with HTTP 202.",
    "After the run: chaos-target answered /reset with HTTP 200.",
]
# The promise of the p95, and the p95 of the run with the breaker: at most
# 1.5 times the 22 ms of the baseline.
PROMISED_P95_MS = 50
FALLBACK_P95_MS = 33
# The provider takes 400 ms more for each payment, so a checkout that waits
# for it takes over 300 ms.
WAITED_MS = 300
# The calls of Reset the lab, in order, as the lab table has them.
RESET = ["shop", "chaos-target", "lab-pg-standby", "lab-pg-primary", "lab-pg-standby"]
RUNS_FILE = ".resilience-proof-runs.json"
STOP_AFTER_S = float(os.environ.get("RESILIENCE_STOP_AFTER_S", "20"))
# A shop, a pair and a payment provider left broken by hand, from inside the
# labs container, which holds the control token and the password of the
# superuser: the shop calls the orders app, the primary crashes and the
# standby is promoted, and the payment provider is slow for 15 s. Nothing
# of it is printed but the states.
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
print(call("http://chaos-target:5000/fault", {"fault": "latency", "duration_s": 15})["fault"])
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
    """Wait until the shop works alone on build 1.0.0, the primary takes
    writes, the standby streams, the orders app writes to the primary and the
    payment provider runs no fault; the last answer."""
    deadline = time.monotonic() + wait
    while True:
        _, targets = stack.lab("/api/targets")
        shop = targets.get("shop") or {}
        primary = targets.get("primary") or {}
        standby = targets.get("standby") or {}
        orders = targets.get("orders") or {}
        payment = targets.get("payment") or {}
        good = (
            shop.get("answers") is True
            and shop.get("build") == "1.0.0"
            and shop.get("calls_orders") is False
            and shop.get("calls_payment") is False
            and primary.get("takes_writes") is True
            and standby.get("replication") == "streaming"
            and standby.get("takes_writes") is False
            and orders.get("takes_orders") is True
            and str(orders.get("server", "")).startswith("lab-pg-primary:")
            and payment.get("answers") is True
            and payment.get("fault") is None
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
        "the shop works alone, the primary takes writes, the standby streams, "
        "the orders app writes to the primary and the payment provider runs no "
        f"fault ({targets})",
    )
    _, plan = stack.lab("/api/reset")
    stack.line(
        plan.get("calls") == len(RESET)
        and plan.get("hard") == "make lab-reset LAB=resilience",
        f"Reset of the resilience lab makes {len(RESET)} calls ({plan})",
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
    stack.line(
        states[:1] == ["done"] and len(states) == 3,
        f"payday: the lesson is done, and two lessons follow it ({states})",
    )
    run_id = check_saved(stack, record)
    stack.keep_run("lesson", run_id)
    check_dr_page(stack, run_id)
    check_evidence(stack, run_id)


def run_slow_lesson(stack, lesson_id, choice, build, paid):
    """Predict and run a lesson of a slow payment provider through the shell;
    its finished record."""
    status, run = stack.lab(f"/api/lessons/{lesson_id}/runs", {"choice": choice})
    if not stack.line(
        status == 202, f"{lesson_id}: the lesson starts ({status}: {run})"
    ):
        return None
    # While the run goes on, the shop pays at the provider on the build of
    # the lesson, and the provider is slow.
    deadline = time.monotonic() + 120
    paying = slow = False
    while time.monotonic() < deadline and not (paying and slow):
        _, targets = stack.lab("/api/targets")
        shop = targets.get("shop") or {}
        paying = paying or (
            shop.get("calls_payment") is True and shop.get("build") == build
        )
        slow = slow or (targets.get("payment") or {}).get("fault") == "latency"
        time.sleep(1)
    stack.line(
        paying,
        f"{lesson_id}: during the run the shop pays at the payment provider on "
        f"build {build}",
    )
    stack.line(slow, f"{lesson_id}: during the run the payment provider is slow")
    record = wait_for(stack, run["id"], 300)
    checks = record.get("checks") or []
    failed = [check["fact"] for check in checks if not check["passed"]]
    stack.line(
        record.get("status") == "completed" and checks and not failed,
        f"{lesson_id}: every check of the lesson passed ({record.get('status')}, "
        f"failed {failed}: {record.get('explanation')})",
    )
    said = next((row for row in checks if row.get("fact") == PAID), {})
    stack.line(said.get("seen") == paid, f"{lesson_id}: the shop {paid} ({said})")
    hooks = [
        event["message"]
        for event in record.get("events") or []
        if event["message"].startswith(("Before the run: ", "After the run: "))
        and "answered" in event["message"]
    ]
    stack.line(
        hooks == SLOW_HOOKS,
        f"{lesson_id}: the lab ended the fault and switched the shop before and "
        f"after the run ({hooks})",
    )
    prediction = record.get("prediction") or {}
    stack.line(
        prediction.get("right") is True and bool(prediction.get("explain")),
        f"{lesson_id}: the prediction is judged right ({prediction.get('right')})",
    )
    good, targets = targets_back(stack)
    stack.line(
        good,
        f"{lesson_id}: after the run the shop works alone on build 1.0.0 and the "
        f"payment provider runs no fault ({targets})",
    )
    return record


def window_p95s(record):
    return [window.get("p95_ms") or 0 for window in record.get("windows") or []]


def check_kept(stack, record, lesson_id, title):
    """The run says it is saved, Krönika holds it in the environment lab
    under its title, and the DORA view of Demo Firm does not cite it."""
    kronika = record.get("kronika") or {}
    url = kronika.get("url", "")
    run_id = url.rsplit("/", 1)[-1]
    status, detail = stack.ask(f"/api/experiments/{run_id}")
    experiment = detail.get("experiment") or {}
    stack.line(
        kronika.get("saved") is True
        and status == 200
        and experiment.get("target_environment") == "lab"
        and experiment.get("name") == title,
        f"{lesson_id}: Krönika holds the run in the environment lab under its "
        f"title ({status}, {experiment.get('name')}, "
        f"{experiment.get('target_environment')})",
    )
    demo = cited_by(stack, DEMO_LEI, run_id)
    stack.line(not demo, f"{lesson_id}: Demo Firm does not cite the run ({demo})")
    return run_id


def slow_third_party(stack):
    """A slow third party on build 1.0.0, then A timeout and a fallback on
    build 1.5.0, with the same slow payment provider."""
    (slow_id, slow_choice, slow_build, slow_paid), fallback_lesson = SLOW_LESSONS
    record = run_slow_lesson(stack, slow_id, slow_choice, slow_build, slow_paid)
    if record:
        load = record.get("load") or {}
        p95s = window_p95s(record)
        states = {
            row.get("id"): row.get("state") for row in record.get("objectives") or []
        }
        print(
            f"     {slow_id}: p95 {load.get('p95_ms')} ms, errors "
            f"{load.get('error_rate')}, windows {[round(p) for p in p95s]}",
            flush=True,
        )
        stack.line(
            record.get("native_status") == "deviated"
            and states == {"p95-at-most-50ms": "breached", "no-errors": "met"},
            f"{slow_id}: the p95 breaks its promise and no checkout fails "
            f"({record.get('native_status')}, {states})",
        )
        stack.line(
            len(p95s) >= 14
            and p95s[0] < PROMISED_P95_MS
            and sum(p95 > WAITED_MS for p95 in p95s) >= 10,
            f"{slow_id}: the first window is fast, and each window after the fault "
            f"waits for the provider ({[round(p) for p in p95s]})",
        )
        stack.keep_run(
            slow_id,
            check_kept(
                stack,
                record,
                slow_id,
                "lab resilience a slow third party on build 1.0.0",
            ),
        )
    fallback_id, choice, build, paid = fallback_lesson
    record = run_slow_lesson(stack, fallback_id, choice, build, paid)
    if record:
        load = record.get("load") or {}
        p95s = window_p95s(record)
        states = {
            row.get("id"): row.get("state") for row in record.get("objectives") or []
        }
        print(
            f"     {fallback_id}: p95 {load.get('p95_ms')} ms, errors "
            f"{load.get('error_rate')}, windows {[round(p) for p in p95s]}",
            flush=True,
        )
        stack.line(
            record.get("native_status") == "completed"
            and states == {"p95-at-most-50ms": "met", "no-errors": "met"},
            f"{fallback_id}: the p95 keeps its promise and no checkout fails "
            f"({record.get('native_status')}, {states})",
        )
        stack.line(
            isinstance(load.get("p95_ms"), (int, float))
            and load["p95_ms"] <= FALLBACK_P95_MS
            and sum(p95 > PROMISED_P95_MS for p95 in p95s) <= 1,
            f"{fallback_id}: the p95 stays within 1.5 times the baseline "
            f"({load.get('p95_ms')} ms, at most {FALLBACK_P95_MS} ms)",
        )
        stack.keep_run(
            fallback_id,
            check_kept(
                stack,
                record,
                fallback_id,
                "lab resilience a slow third party on build 1.5.0",
            ),
        )
    _, lessons = stack.lab("/api/lessons")
    states = [item["state"] for item in lessons.get("lessons", [])]
    stack.line(
        states == ["done", "done", "done"], f"the three lessons are done ({states})"
    )


def first_lesson_of(stack, lab, lesson_id, choice, wait=400):
    """Run the first lesson of another lab of the shell; its finished record."""
    status, run = stack.lab(
        f"/api/lessons/{lesson_id}/runs", {"choice": choice}, lab=lab
    )
    if not stack.line(status == 202, f"{lab}: {lesson_id} starts ({status}: {run})"):
        return {}
    return wait_for(stack, run["id"], wait, lab=lab)


def other_labs(stack):
    """After the resilience runs, the performance lab finds the shop alone on
    build 1.0.0, the DR lab finds lab-pg-primary as the primary, and the
    chaos lab finds its target with no fault: their first lessons pass."""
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
    status, run = stack.lab(
        "/api/runs", {"scenario_id": "latency", "armed": True}, lab="chaos"
    )
    chaos = wait_for(stack, run.get("id"), 400, lab="chaos") if status == 202 else {}
    stack.line(
        chaos.get("status") == "completed",
        f"chaos: the lesson latency passes on the target the resilience runs put "
        f"back ({status}, {chaos.get('status')}: {chaos.get('explanation')})",
    )


def reset(stack):
    """A shop, a pair and a payment provider broken by hand, then Reset the
    lab through the shell."""
    done = stack.run("exec", "-T", "labs", "python", "-", stdin=BREAK, timeout=180)
    said = done.stdout.split()
    stack.line(
        done.returncode == 0 and said[:4] == ["on", "stopped", "t", "latency"],
        f"broken by hand: the shop calls the orders app, the primary crashed, "
        f"the standby was promoted and the payment provider is slow ({said}, "
        f"{done.stderr.strip()[-200:]})",
    )
    deadline = time.monotonic() + 60
    targets = {}
    while time.monotonic() < deadline:
        _, targets = stack.lab("/api/targets")
        if (targets.get("standby") or {}).get("takes_writes") is True:
            break
        time.sleep(2)
    stack.line(
        (targets.get("standby") or {}).get("takes_writes") is True
        and (targets.get("shop") or {}).get("calls_orders") is True
        and (targets.get("payment") or {}).get("fault") == "latency",
        f"the lab shows the standby taking writes, the shop calling the orders "
        f"app and the payment provider slow ({targets})",
    )
    status, answer = stack.lab("/api/reset", {}, timeout=240)
    stack.line(
        status == 200 and answer.get("reset") == RESET,
        f"Reset the lab answers ({status}: {answer})",
    )
    good, targets = targets_back(stack)
    stack.line(
        good,
        "after Reset the shop works alone, the pair is a primary and a "
        f"streaming standby, and the payment provider runs no fault ({targets})",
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
    "slow-third-party": slow_third_party,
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
