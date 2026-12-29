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
fails, and the runs land in Krönika. Then The GameDay: one shared load,
the slow third party and the failover under it, the shop switched between
them, a score with its load impact and the exit code that follows it, the
forecast saved as the estimate block of the failover, each run in Krönika
under Tumult Learning Lab with its verdicts, and the GameDay on the
GameDays page in the environment lab, for the team learners and the user
learner, never under Demo Firm. Then Read the evidence: each answer of the
lesson is what Krönika shows the user learner on the DR page of the shop,
the pages of the runs, the GameDays page and the DORA view of Tumult
Learning Lab, and the right answers finish it. Then From budget to
evidence: lab-setup has saved the three lab SLOs as admin and reviewer has
activated them; Krönika reads care for the SLO of the checkout, from the 14
days of made-up traffic lab-setup sent; the lab reads that advice, does not
start the heavy test and says why, and runs the small test; its run names
the SLO, keeps what it cost and the advice at its start, and the DORA view
of Tumult Learning Lab lists it under Art. 25 for Checkout, with the SLO,
what the run cost it and the band care at its start. After them the performance
lab, the DR lab and the chaos lab run their first lesson on the targets the
runs put back. Reset puts back a shop, a pair and a payment provider left broken by
hand, a stopped run leaves them put back, and make lab-reset
LAB=resilience keeps the runs of Krönika. The verdict of each run says
what tumult slo check found against the SLO of the shop, and that of The
GameDay says where to read what each of its runs cost it.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there. The stages keep the ids of their runs in Krönika in the
copy, so a later stage can ask for them.

    python3 scripts/proof/resilience-lab/check.py STAGE --clone PATH

STAGE is lesson, slow-third-party, gameday, evidence, budget, other-labs,
reset, stop or after-reset.
"""

import argparse
import http.cookiejar
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

# The readout of the lab says its numbers in words with duration_words: the
# proof checks the words against the numbers the same way.
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "resilience-lab"))
# The journal of a run downloaded from the lab is read with the reader of
# the lab kit, which needs the standard library alone.
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "labs/kit"))

from labkit.journal_reader import read_toon  # noqa: E402
from reslab.words import duration_words  # noqa: E402

PROJECT = "tumult-demo"
# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

SHELL = ports.url("LABS_PORT", "")
DEMO_LEI = "529900T8BM49AURSDO55"
LAB_LEI = "TMLT00LEARNLAB000165"
FILES = ("demo", "kronika", "labs")
LESSON = "payday-failover"
RIGHT = 1
SLO = "lab-checkout-availability"
# What tumult slo check may say of the run of each lesson: the failover
# fails checkouts; a slow third party may or may not; a GameDay holds many
# runs, so the lab gives no result and says where to read each.
SLO_RESULTS = {
    "payday-failover": ("missed",),
    "slow-third-party": ("met", "missed"),
    "timeout-and-fallback": ("met", "missed"),
    "the-gameday": (None,),
    "budget-to-evidence": ("met",),
}
WRITES_TO = "step.orders-app-writes-to-the-standby.body.server"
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
# the build of the shop, and the value the lesson checks of the fallbacks
# the shop counts, which its step how-the-shop-paid reads: 0 when it waited
# for each payment, at least 1 when it answered with its fallback.
SLOW_LESSONS = (
    ("slow-third-party", 1, "1.0.0", 0),
    ("timeout-and-fallback", 2, "1.5.0", 1),
)
PAID = "step.how-the-shop-paid.body.payment.fallbacks"
PAID_WORDS = {0: "waited for each payment", 1: "answered with its fallback"}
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
# The lessons of the lab: four that run, and Read the evidence, which reads
# what they left in Krönika.
LESSON_COUNT = 6
RUN_LESSON_COUNT = 4
EVIDENCE_LESSON = "read-the-evidence"
# From budget to evidence: its tests, the heavy one first, and the place of
# the lesson in the manifest.
BUDGET_LESSON = "budget-to-evidence"
BUDGET_HEAVY, BUDGET_SMALL = 0, 1
BUDGET_PLACE = 5
BUDGET_TITLE = "lab resilience the small test of the checkout"
BUDGET_CHECKS = 8
# The SLOs lab-setup saves and reviewer activates, one for each lab target.
LAB_SLOS = (
    "lab-checkout-availability",
    "lab-orders-availability",
    "lab-teaching-api-availability",
)
MANIFEST = "resilience-lab/reslab/lessons.json"
# The GameDay: its right forecast, the RTO that forecast names, its hooks
# in order (the fault ended, the pair reset and the shop set for the first
# run before the day; the shop alone, the fault ended and the pair reset
# after it), the titles of its runs, and the bar of its score.
GAMEDAY_LESSON = "the-gameday"
GAMEDAY_CHOICE = 0
FORECAST_RTO_S = 15
GAMEDAY_HOOKS = (
    ["Before the run: chaos-target answered /reset with HTTP 200."]
    + [
        f"Before the run: {target} answered {call} with HTTP 200."
        for target, call in PAIR
    ]
    + ["Before the run: shop answered /admin/build with HTTP 202."]
    + ["After the run: shop answered /admin/build with HTTP 202."]
    + ["After the run: chaos-target answered /reset with HTTP 200."]
    + [
        f"After the run: {target} answered {call} with HTTP 200."
        for target, call in PAIR
    ]
)
GAMEDAY_RUNS = (
    "lab resilience gameday a slow third party on build 1.5.0",
    "lab resilience gameday payday failover of the checkout",
)
BAR = 0.9
# The calls of Reset the lab, in order, as the lab table has them.
RESET = ["shop", "chaos-target", "lab-pg-standby", "lab-pg-primary", "lab-pg-standby"]
# The last step of the reset checks that the orders app works again.
CHECKS = ["dr-orders"]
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


def check_slo_line(stack, name, lesson_id, record):
    """The verdict of the run says what tumult slo check found against the
    SLO of the shop."""
    problem = slo_line_problem(record, SLO, SLO_RESULTS[lesson_id])
    stack.line(
        problem is None,
        f"{name}: the verdict says what the run did to the SLO of the shop "
        f"({problem or record['slo_check']['words']})",
    )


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
        plan.get("calls") == len(RESET) + len(CHECKS)
        and plan.get("hard") == "make lab-reset LAB=resilience",
        f"Reset of the resilience lab makes {len(RESET) + len(CHECKS)} calls ({plan})",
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
    check_slo_line(stack, name, LESSON, record)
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
        states[:1] == ["done"] and len(states) == LESSON_COUNT,
        f"payday: the lesson is done, and {LESSON_COUNT - 1} lessons follow it "
        f"({states})",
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
    stack.line(
        said.get("value") == paid and said.get("passed") is True,
        f"{lesson_id}: the shop {PAID_WORDS[paid]} ({said})",
    )
    check_slo_line(stack, lesson_id, lesson_id, record)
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
    # The browser part may have run The GameDay already.
    stack.line(
        states[:3] == ["done", "done", "done"] and states[3:4] in (["new"], ["done"]),
        f"the three lessons are done, and The GameDay is open ({states})",
    )


def run_gameday(stack):
    """Forecast and run The GameDay through the shell; its finished record.
    While it runs, the shop pays at the provider on build 1.5.0, then calls
    the orders app on build 1.0.0: the second run switched it."""
    status, run = stack.lab(
        f"/api/lessons/{GAMEDAY_LESSON}/runs", {"choice": GAMEDAY_CHOICE}
    )
    if not stack.line(status == 202, f"gameday: the lesson starts ({status}: {run})"):
        return None
    deadline = time.monotonic() + 240
    paying = calling = False
    while time.monotonic() < deadline and not (paying and calling):
        _, targets = stack.lab("/api/targets")
        shop = targets.get("shop") or {}
        paying = paying or (
            shop.get("calls_payment") is True and shop.get("build") == "1.5.0"
        )
        calling = calling or (
            paying and shop.get("calls_orders") is True and shop.get("build") == "1.0.0"
        )
        time.sleep(1)
    stack.line(
        paying and calling,
        "gameday: the shop pays at the provider on build 1.5.0 in run 1, then "
        "calls the orders app on build 1.0.0 in run 2",
    )
    record = wait_for(stack, run["id"], 600)
    checks = record.get("checks") or []
    failed = [check["fact"] for check in checks if not check["passed"]]
    stack.line(
        record.get("status") == "completed" and checks and not failed,
        f"gameday: every check of the lesson passed ({record.get('status')}, "
        f"failed {failed}: {record.get('explanation')})",
    )
    check_slo_line(stack, "gameday", GAMEDAY_LESSON, record)
    return record


def check_day(stack, record):
    """The score of the day, its load impact, the exit code, each run and
    the windows of the shared load, as the record of the lab has them."""
    day = record.get("gameday") or {}
    print(
        f"     gameday: score {day.get('score')}, load impact "
        f"{day.get('load_impact')}, exit code {record.get('exit_code')}",
        flush=True,
    )
    stack.line(
        record.get("native_status") == "completed"
        and record.get("exit_code") == 0
        and day.get("passed") is True
        and day.get("exit_follows_score") is True
        and isinstance(day.get("score"), (int, float))
        and day["score"] >= BAR,
        f"gameday: the score of the day reaches the bar of {BAR} and tumult "
        f"gameday run exited 0 ({day.get('words')})",
    )
    stack.line(
        isinstance(day.get("load_impact"), (int, float))
        and 0.6 < day["load_impact"] < 1,
        "gameday: the score has a load impact, and the shared load saw the "
        f"outage of the failover ({day.get('load_impact')})",
    )
    runs = record.get("runs") or []
    stack.line(
        tuple(run.get("title") for run in runs) == GAMEDAY_RUNS
        and [run.get("status") for run in runs] == ["completed", "completed"]
        and not any(run.get("own_load") for run in runs),
        "gameday: both runs completed in order, and neither has a load of its own "
        f"({[(run.get('title'), run.get('status')) for run in runs]})",
    )
    recovery = (runs[1].get("recovery") or {}) if len(runs) == 2 else {}
    rto, rpo = recovery.get("rto_measured_s"), recovery.get("rpo_measured_s")
    stack.line(
        isinstance(rto, (int, float))
        and 1 <= rto <= 30
        and isinstance(rpo, (int, float))
        and 0 <= rpo <= 5,
        f"gameday: the failover run met its RTO and its RPO ({rto} s, {rpo} s)",
    )
    windows = record.get("windows") or []
    failed = {
        item.get("run") for item in windows if (item.get("error_rate") or 0) > 0.5
    }
    stack.line(
        len(windows) >= 45
        and {item.get("run") for item in windows} >= {1, 2}
        and failed == {2},
        f"gameday: the windows of the day say the run each saw, and only run 2 "
        f"has windows of failed checkouts ({len(windows)} windows, {failed})",
    )
    prediction = record.get("prediction") or {}
    stack.line(
        prediction.get("right") is True,
        f"gameday: the forecast is judged right ({prediction.get('right')})",
    )
    hooks = [
        event["message"]
        for event in record.get("events") or []
        if event["message"].startswith(("Before the run: ", "After the run: "))
        and "answered" in event["message"]
    ]
    stack.line(
        hooks == GAMEDAY_HOOKS,
        "gameday: the lab ended the fault, reset the pair and set the shop before "
        f"the day, and put them back after it ({hooks})",
    )


def check_forecast(stack, record):
    """The forecast is the estimate block of the failover run in the journal
    of the GameDay, and Tumult judged it."""
    opener = stack.openers["resilience"]
    request = urllib.request.Request(
        f"{SHELL}/resilience/api/runs/{record['id']}/journal"
    )
    try:
        with opener.open(request, timeout=30) as answer:
            journal = read_toon(answer.read().decode())
    except (OSError, ValueError) as error:
        stack.line(False, f"gameday: the journal of the day can be read ({error})")
        return None
    runs = journal.get("experiment_journals") or []
    failover = runs[1] if len(runs) == 2 else {}
    estimate = failover.get("estimate") or {}
    analysis = failover.get("analysis") or {}
    stack.line(
        estimate.get("expected_recovery_s") == FORECAST_RTO_S
        and estimate.get("expected_outcome") == "recovered"
        and isinstance(analysis.get("estimate_recovery_delta_s"), (int, float))
        and analysis.get("estimate_accuracy") == 1,
        f"gameday: the forecast is the estimate block of the failover run, and "
        f"Tumult judged it ({estimate}, {analysis})",
    )
    return journal


def learner_token(stack):
    """A token of the user learner, given by admin; '' when there is none."""
    _, users = stack.ask("/api/users")
    learner = next(
        (u["id"] for u in users.get("users", []) if u.get("username") == "learner"),
        "",
    )
    status, minted = stack.request(
        stack.kronika + "/api/tokens",
        {"name": "resilience-proof", "user_id": learner},
        token=stack.admin,
    )
    return minted.get("token", "") if status == 201 else ""


def check_day_kept(stack, record, journal):
    """Each run of the day is in Krönika under Tumult Learning Lab with its
    verdicts, and the GameDay is on the GameDays page in the environment
    lab, scored for the team learners and seen by learner, never under Demo
    Firm."""
    kronika = record.get("kronika") or {}
    runs = kronika.get("runs") or []
    stack.line(
        kronika.get("saved") is True and len(runs) == 2,
        f"gameday: the lab says the GameDay and its 2 runs are saved in Krönika "
        f"({kronika.get('message') or kronika.get('reason')})",
    )
    wanted = ({"checkouts-work": "met"}, {"rto": "met", "rpo": "met"})
    for number, (item, states) in enumerate(zip(runs, wanted, strict=False), start=1):
        run_id = item.get("url", "").rsplit("/", 1)[-1]
        status, detail = stack.ask(f"/api/experiments/{run_id}")
        experiment = detail.get("experiment") or {}
        verdicts = {
            row.get("nfr_id"): row.get("state")
            for row in (detail.get("evidence") or {}).get("objectives") or []
        }
        stack.line(
            status == 200
            and experiment.get("target_environment") == "lab"
            and experiment.get("name") == GAMEDAY_RUNS[number - 1]
            and states.items() <= verdicts.items(),
            f"gameday: Krönika holds run {number} in the environment lab with its "
            f"verdicts ({status}, {experiment.get('name')}, {verdicts})",
        )
        demo = cited_by(stack, DEMO_LEI, run_id)
        stack.line(not demo, f"gameday: Demo Firm does not cite run {number} ({demo})")
        stack.keep_run(f"gameday-{number}", run_id)
    if len(runs) == 2:
        failover = runs[1].get("url", "").rsplit("/", 1)[-1]
        lab = cited_by(stack, LAB_LEI, failover)
        stack.line(
            bool(lab),
            f"gameday: Tumult Learning Lab cites the failover in DORA ({lab})",
        )
    day = kronika.get("gameday") or {}
    gameday_id = str(day.get("url", "")).rsplit("/", 1)[-1]
    status, scores = stack.ask(f"/api/gamedays/{gameday_id}/scoreboard")
    campaign = next(
        (
            row
            for row in scores.get("campaigns", [])
            if row.get("run_id") == (journal or {}).get("gameday_id")
        ),
        {},
    )
    teams = {step.get("team") for step in campaign.get("steps") or []}
    stack.line(
        day.get("saved") is True
        and campaign.get("env") == "lab"
        and campaign.get("source") == "cli"
        and campaign.get("state") == "passed"
        and campaign.get("tier") == "gold"
        and teams == {"learners"},
        f"gameday: the GameDays page holds the campaign in the environment lab, "
        f"from the CLI, passed and gold, for the team learners ({status}, "
        f"{campaign.get('env')}, {campaign.get('source')}, {campaign.get('state')}, "
        f"{campaign.get('tier')}, {teams})",
    )
    token = learner_token(stack)
    status, seen = stack.request(
        stack.kronika + f"/api/gamedays/{gameday_id}/scoreboard", token=token
    )
    stack.line(
        bool(token)
        and status == 200
        and any(
            row.get("run_id") == (journal or {}).get("gameday_id")
            for row in seen.get("campaigns", [])
        ),
        f"gameday: the user learner sees the campaign of the GameDay ({status})",
    )


def gameday(stack):
    """The GameDay after the three lessons before it: the score, the runs,
    the forecast, Krönika and the targets put back."""
    record = run_gameday(stack)
    if record is None:
        return
    check_day(stack, record)
    journal = check_forecast(stack, record)
    check_day_kept(stack, record, journal)
    good, targets = targets_back(stack)
    stack.line(
        good,
        "gameday: after the day the shop works alone on build 1.0.0, the pair is "
        f"a primary and a streaming standby, and the provider has no fault ({targets})",
    )
    _, lessons = stack.lab("/api/lessons")
    states = [item["state"] for item in lessons.get("lessons", [])]
    stack.line(
        states[:RUN_LESSON_COUNT] == ["done"] * RUN_LESSON_COUNT
        and len(states) == LESSON_COUNT,
        f"the four lessons that run are done ({states})",
    )


def right_answers(root):
    """The place of the right answer of each question of Read the evidence,
    from the lesson manifest of the tree at `root`."""
    manifest = json.loads((Path(root) / MANIFEST).read_text())
    lesson = next(item for item in manifest["lessons"] if item["id"] == EVIDENCE_LESSON)
    return {
        question["id"]: question["choices"].index(question["answer"])
        for question in lesson["questions"]
    }


def reading_pages(root):
    """The pages of Krönika that Read the evidence links to, in order."""
    manifest = json.loads((Path(root) / MANIFEST).read_text())
    lesson = next(item for item in manifest["lessons"] if item["id"] == EVIDENCE_LESSON)
    return [item["kronika"] for item in lesson["reading"]]


def as_learner(stack, token, path):
    """What the user learner reads at `path` of Krönika."""
    return stack.request(stack.kronika + path, token=token)


def answer_failover_targets(stack, token):
    """The DR page of the shop lists the failovers, and Payday failover met
    its RTO and its RPO."""
    runs = stack.runs()
    page = reading_pages(stack.path)[0]
    path = "/api" + page
    _, view = as_learner(stack, token, path)
    tests = {test.get("evidence_id"): test for test in view.get("tests", [])}
    payday = tests.get(runs.get("lesson"), {})
    rto, rpo = payday.get("rto_measured_s"), payday.get("rpo_measured_s")
    stack.line(
        payday.get("verdict") == "met"
        and isinstance(rto, (int, float))
        and 0 < rto < 30
        and isinstance(rpo, (int, float))
        and 0 <= rpo < 5,
        f"evidence: the DR page of the shop shows Payday failover met its RTO "
        f"and RPO (RTO {rto} s, RPO {rpo} s, {payday.get('verdict')})",
    )
    stack.line(
        runs.get("gameday-2") in tests and runs.get("slow-third-party") not in tests,
        "evidence: the DR page of the shop lists the failover of the GameDay, and "
        f"no run of a slow third party ({len(tests)} tests)",
    )


def answer_slo_cost(stack, token):
    """The page of Payday failover shows an outage that burned under 1 % of
    the budget and would not meet the criterion of RTS 2024/1772."""
    run_id = stack.runs().get("lesson")
    _, detail = as_learner(stack, token, f"/api/experiments/{run_id}")
    slos = (detail.get("evidence") or {}).get("slos") or [{}]
    burned = slos[0].get("budget_burned")
    rts = slos[0].get("rts") or {}
    stack.line(
        isinstance(burned, (int, float))
        and 0 < burned < 0.01
        and rts.get("criterion_met") is False,
        f"evidence: the run of Payday failover burned {burned} of the budget, "
        f"criterion met {rts.get('criterion_met')}",
    )


def answer_slow_p95(stack, token):
    """The Experiments page of the lesson finds both runs of a slow third
    party, and the one on build 1.0.0 broke its p95 with no failed checkout."""
    runs = stack.runs()
    page = reading_pages(stack.path)[1]
    _, listed = as_learner(stack, token, "/api" + page)
    ids = {row.get("id") for row in listed.get("experiments", [])}
    slow, fallback = runs.get("slow-third-party"), runs.get("timeout-and-fallback")
    stack.line(
        {slow, fallback} <= ids and runs.get("lesson") not in ids,
        f"evidence: the link to the Experiments page finds both runs of a slow "
        f"third party ({len(ids)} runs)",
    )
    _, detail = as_learner(stack, token, f"/api/experiments/{slow}")
    states = {
        row.get("nfr_id"): row.get("state")
        for row in (detail.get("evidence") or {}).get("objectives") or []
    }
    stack.line(
        states == {"p95-at-most-50ms": "breached", "no-errors": "met"},
        f"evidence: the run on build 1.0.0 broke its p95 and no checkout failed "
        f"({states})",
    )


def answer_gameday_score(stack, token):
    """Each campaign of the GameDays page that the CLI sent in the
    environment lab is gold, at 0.90 or more, with its two runs."""
    _, days = as_learner(stack, token, "/api/gamedays")
    campaigns = []
    for day in days.get("gamedays", []):
        _, scores = as_learner(
            stack, token, f"/api/gamedays/{urllib.parse.quote(day['id'])}/scoreboard"
        )
        campaigns += [
            row
            for row in scores.get("campaigns", [])
            if row.get("source") == "cli" and row.get("env") == "lab"
        ]
    stack.line(
        bool(campaigns)
        and all(
            row.get("tier") == "gold"
            and (row.get("score") or {}).get("overall", 0) >= BAR
            and len(row.get("steps") or []) == 2
            for row in campaigns
        ),
        "evidence: the GameDays page shows each campaign of the lab gold at "
        f"{BAR:.2f} or more, with its two runs "
        f"({[(row.get('tier'), (row.get('score') or {}).get('overall')) for row in campaigns]})",
    )


def row_of(stack, token, article, row_id):
    """The row `row_id` of the DORA view of the lab, as the learner reads it."""
    _, doc = as_learner(stack, token, f"/api/dora/{article}?lei={LAB_LEI}")
    return next(
        (row for row in doc.get("requirements", []) if row.get("id") == row_id), {}
    )


def records_of(row, function="lab-0001"):
    """`{record: (outcome, counts for)}` of a function in a row."""
    cell = next(
        (e for e in row.get("entities", []) if e.get("entity_id") == function), {}
    )
    return {
        e.get("evidence_id"): (e.get("outcome"), e.get("v"))
        for e in cell.get("evidence") or []
    }


def answer_switchover(stack, token):
    """Art. 11(6), second subparagraph, lists both failovers under Checkout."""
    runs = stack.runs()
    row = row_of(stack, token, "11", "dora.art11.6.sub2")
    held = records_of(row)
    others = {**records_of(row, "lab-0002"), **records_of(row, "lab-0003")}
    stack.line(
        {runs.get("lesson"), runs.get("gameday-2")} <= set(held)
        and runs.get("slow-third-party") not in held
        and runs.get("lesson") not in others,
        f"evidence: Art. 11(6), second subparagraph, lists both failovers under "
        f"Checkout ({len(held)} records)",
    )


def answer_capacity(stack, token):
    """RTS 2024/1774 Art. 9 lists the runs of a slow third party under
    Checkout, the one on build 1.0.0 failed at 50 %, and not Payday
    failover."""
    runs = stack.runs()
    held = records_of(row_of(stack, token, "rts1774", "rts1774.art9"))
    slow = held.get(runs.get("slow-third-party"))
    fallback = held.get(runs.get("timeout-and-fallback"))
    stack.line(
        slow == ("failed", 0.5)
        and fallback == ("passed", 1.0)
        and runs.get("lesson") not in held,
        f"evidence: Art. 9 counts build 1.0.0 failed at 50 % and build 1.5.0 "
        f"passed at 100 %, and not Payday failover ({slow}, {fallback})",
    )


def answer_scenarios(stack, token):
    """The plan scenarios of Checkout that the runs name have a passing test."""
    _, view = as_learner(stack, token, f"/api/dora?lei={LAB_LEI}")
    checkout = next(
        (
            item
            for item in (view.get("scenarios") or {}).get("functions", [])
            if item.get("entity_id") == "lab-0001"
            and item.get("row") == "rts1774.art26"
        ),
        {},
    )
    passed = {
        item.get("id")
        for item in checkout.get("scenarios") or []
        if item.get("state") == "passed"
    }
    stack.line(
        passed == {"switchover", "third_party_failure", "ict_asset_failure"},
        f"evidence: the plan scenarios of Checkout that passed are those the runs "
        f"name ({sorted(passed)})",
    )


# The check of the answer of each question of Read the evidence.
EVIDENCE_CHECKS = {
    "failover-targets": answer_failover_targets,
    "slo-cost": answer_slo_cost,
    "slow-p95": answer_slow_p95,
    "gameday-score": answer_gameday_score,
    "switchover": answer_switchover,
    "capacity": answer_capacity,
    "scenarios": answer_scenarios,
}


def evidence(stack):
    """Read the evidence: each answer is what Krönika shows the user learner,
    and the right answers finish the lesson."""
    _, lessons = stack.lab("/api/lessons")
    states = {item["id"]: item["state"] for item in lessons.get("lessons", [])}
    stack.line(
        states.get(EVIDENCE_LESSON) in {"new", "tried", "done"},
        f"evidence: the lesson is open after The GameDay ({states.get(EVIDENCE_LESSON)})",
    )
    token = learner_token(stack)
    if not stack.line(bool(token), "evidence: admin gives the user learner a token"):
        return
    for check in EVIDENCE_CHECKS.values():
        check(stack, token)
    status, answered = stack.lab(
        f"/api/lessons/{EVIDENCE_LESSON}/answers",
        {"answers": right_answers(stack.path)},
    )
    stack.line(
        status == 200 and answered.get("done") is True,
        f"evidence: the right answers finish the lesson ({status}: {answered})",
    )
    _, lessons = stack.lab("/api/lessons")
    states = [item["state"] for item in lessons.get("lessons", [])]
    stack.line(
        states[:BUDGET_PLACE] == ["done"] * BUDGET_PLACE
        and len(states) == BUDGET_PLACE + 1
        and states[BUDGET_PLACE] in {"new", "tried", "done"},
        f"the five lessons are done, and From budget to evidence is open ({states})",
    )


def manifest_lesson(root, lesson_id):
    """The lesson `lesson_id` of the manifest of the lab in the copy."""
    lessons = json.loads((Path(root) / MANIFEST).read_text())["lessons"]
    return next(item for item in lessons if item["id"] == lesson_id)


def check_activated(stack):
    """lab-setup saved each lab SLO as admin, and reviewer activated it."""
    for slo_id in LAB_SLOS:
        status, detail = stack.ask(f"/api/slos/{slo_id}")
        versions = detail.get("versions") or [{}]
        steps = [(item.get("saved_by"), item.get("status")) for item in versions]
        stack.line(
            status == 200
            and (detail.get("slo") or {}).get("environment") == "lab"
            and steps[0] == ("reviewer", "active")
            and ("admin", "draft") in steps,
            f"budget: admin saved the SLO {slo_id} and reviewer activated it in "
            f"the environment lab ({status}, {steps})",
        )


def advice_now(stack, token):
    """The test advice of the SLO of the checkout as the user learner reads
    it on its page in Krönika: care, from the made-up traffic of the shop
    that lab-setup sent."""
    status, detail = stack.request(f"{stack.kronika}/api/slos/{SLO}", token=token)
    advice = (detail.get("slo") or {}).get("test_advice") or {}
    stack.line(
        status == 200
        and advice.get("band") == "care"
        and isinstance(advice.get("reason"), str),
        f"budget: learner reads the test advice of {SLO} in Krönika: care, from "
        f"the made-up traffic of lab-setup ({status}, {advice})",
    )
    return advice


def check_refused(stack, advice, tests):
    """The lab starts no test the advice does not allow, and says why."""
    band = advice.get("band") or "none"
    if band in tests[BUDGET_HEAVY]["bands"]:
        stack.line(
            False,
            f"budget: the band {band} allows the heavy test, so the lab cannot "
            "refuse it",
        )
        return
    status, answer = stack.lab(
        f"/api/lessons/{BUDGET_LESSON}/runs", {"choice": BUDGET_HEAVY}
    )
    said = str(answer.get("detail", answer))
    stack.line(
        status == 400
        and "does not allow this test now" in said
        and advice.get("reason", "") in said,
        f"budget: the lab does not start the heavy test in the band {band}, and "
        f"says why ({status}: {said})",
    )


def run_budget(stack, advice):
    """Pick and run the small test through the shell; its finished record."""
    status, run = stack.lab(
        f"/api/lessons/{BUDGET_LESSON}/runs", {"choice": BUDGET_SMALL}
    )
    if not stack.line(
        status == 202, f"budget: the small test starts ({status}: {run})"
    ):
        return None
    record = wait_for(stack, run["id"], 300)
    failed = [c["fact"] for c in record.get("checks") or [] if not c["passed"]]
    stack.line(
        record.get("status") == "completed"
        and len(record.get("checks") or []) == BUDGET_CHECKS
        and not failed,
        f"budget: every check of the lesson passed ({record.get('status')}, "
        f"failed {failed}: {record.get('explanation')})",
    )
    kept = record.get("advice") or {}
    stack.line(
        kept.get("read") is True
        and kept.get("band") == advice.get("band")
        and kept.get("reason") == advice.get("reason"),
        f"budget: the run keeps the advice Krönika gave at its start ({kept})",
    )
    check = record.get("slo_check") or {}
    stack.line(
        (check.get("result"), check.get("band")) == ("met", "room"),
        f"budget: tumult slo check says the run alone left the budget in room "
        f"({check.get('result')}, {check.get('band')}: {check.get('reason')})",
    )
    check_slo_line(stack, "budget", BUDGET_LESSON, record)
    hooks = [
        event["message"]
        for event in record.get("events") or []
        if event["message"].startswith(("Before the run: ", "After the run: "))
        and "answered" in event["message"]
    ]
    stack.line(
        hooks == SLOW_HOOKS,
        f"budget: the lab ended the fault and switched the shop before and after "
        f"the run ({hooks})",
    )
    stack.line(
        (record.get("prediction") or {}).get("right") is True,
        f"budget: the pick is judged right ({record.get('prediction')})",
    )
    return record


def check_slo_cited(stack, token, run_id):
    """Art. 25 of the DORA view of Tumult Learning Lab lists the run for
    Checkout, and its evidence cites the SLO the run named with what it
    cost and the band care it had at the start of the run: tumult run in
    the lab reads it from Krönika before its first step."""
    row = row_of(stack, token, "25", "dora.art25.1")
    held = records_of(row)
    stack.line(
        run_id in held,
        f"budget: Art. 25 of Tumult Learning Lab lists the run for Checkout "
        f"({held.get(run_id)})",
    )
    cited = cited_slo(row, run_id)
    stack.line(
        cited.get("band_at_start") == "care"
        and isinstance(cited.get("budget_burned"), (int, float)),
        f"budget: Art. 25 cites the SLO {SLO} with the run, with the band at "
        f"its start {cited.get('band_at_start')} and the budget burned "
        f"{cited.get('budget_burned')} ({cited})",
    )


def cited_slo(row, run_id, function="lab-0001"):
    """The SLO of the checkout as the evidence of `run_id` for `function`
    in the DORA row `row` cites it in its `slos`; {} when it does not."""
    cell = next(
        (e for e in row.get("entities", []) if e.get("entity_id") == function), {}
    )
    found = next(
        (e for e in cell.get("evidence") or [] if e.get("evidence_id") == run_id), {}
    )
    return next((c for c in found.get("slos") or [] if c.get("slo_id") == SLO), {})


def budget(stack):
    """From budget to evidence: the lab SLOs are active, the lab reads the
    advice of the SLO of the checkout as Krönika gives it, refuses a test
    it does not allow, and runs the small test, which the DORA view of
    Tumult Learning Lab lists under Art. 25."""
    _, lessons = stack.lab("/api/lessons")
    states = {item["id"]: item["state"] for item in lessons.get("lessons", [])}
    stack.line(
        states.get(BUDGET_LESSON) in {"new", "tried", "done"},
        f"budget: the lesson is open after Read the evidence "
        f"({states.get(BUDGET_LESSON)})",
    )
    check_activated(stack)
    token = learner_token(stack)
    if not stack.line(bool(token), "budget: admin gives the user learner a token"):
        return
    advice = advice_now(stack, token)
    tests = manifest_lesson(stack.path, BUDGET_LESSON)["tests"]
    _, scenarios = stack.lab("/api/scenarios")
    scenario = next((item for item in scenarios if item.get("id") == BUDGET_LESSON), {})
    stack.line(
        str(scenario.get("slo_url", "")).endswith(f"/slos/{SLO}")
        and str(scenario.get("dora_url", "")).endswith(f"lei={LAB_LEI}"),
        f"budget: the lesson links the SLO page and the DORA view "
        f"({scenario.get('slo_url')}, {scenario.get('dora_url')})",
    )
    check_refused(stack, advice, tests)
    record = run_budget(stack, advice)
    if record is None:
        return
    run_id = check_kept(stack, record, BUDGET_LESSON, BUDGET_TITLE)
    stack.keep_run("budget", run_id)
    _, detail = stack.ask(f"/api/experiments/{run_id}")
    costs = {
        row.get("slo_id"): row
        for row in (detail.get("evidence") or {}).get("slos") or []
    }
    stack.line(
        SLO in costs,
        f"budget: Krönika keeps what the run cost the SLO {SLO} ({costs.get(SLO)})",
    )
    check_slo_cited(stack, token, run_id)
    _, lessons = stack.lab("/api/lessons")
    states = [item["state"] for item in lessons.get("lessons", [])]
    stack.line(
        states == ["done"] * LESSON_COUNT, f"the six lessons are done ({states})"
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
        # The shop starts again on its new build: wait for it too.
        if (targets.get("standby") or {}).get("takes_writes") is True and (
            targets.get("shop") or {}
        ).get("calls_orders") is True:
            break
        time.sleep(2)
    stack.line(
        (targets.get("standby") or {}).get("takes_writes") is True
        and (targets.get("shop") or {}).get("calls_orders") is True
        and (targets.get("payment") or {}).get("fault") == "latency",
        f"the lab shows the standby taking writes, the shop calling the orders "
        f"app and the payment provider slow ({targets})",
    )
    status, answer = stack.lab("/api/reset", {}, timeout=500)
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
    "gameday": gameday,
    "evidence": evidence,
    "budget": budget,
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
