#!/usr/bin/env python3
"""The checks of scripts/proof/perf-lab/proof.sh against the running compose
project tumult-demo: the seven lessons of the performance lab that run go in
the labs shell, each passes its checks, and each run lands in Krönika under
Tumult Learning Lab. The verdict of each run says what tumult slo check
found against the SLO of the shop: nothing to judge for the six lessons
that measure the load only, and missed for the SLO lesson, whose run the
SLO budget panel of Krönika reads too. Krönika lists the SLO of each lab
target as active in the environment lab, for a function of Tumult Learning
Lab: admin saved it and reviewer activated it. learner sees the three, and
Demo Firm cites none. The
regression lesson compares two builds with tumult
perf: its verdict is regressed, and Krönika itself says so on the runs of
the lessons. The last lesson runs nothing: it opens once the SLO lesson is
done and links to the DORA view of Tumult Learning Lab, where the row of
RTS 2024/1774 Art. 9 lists each run of the shop for Checkout (lab-0001),
a deviated run as a failed test at half. The row does not apply to Demo
Firm, and the user learner, who names no legal entity, gets the view of
Tumult Learning Lab with the row.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there.

    python3 scripts/proof/perf-lab/check.py lessons --clone PATH
"""

import argparse
import http.cookiejar
import json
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
LAB = SHELL + "/perf"
DEMO_LEI = "529900T8BM49AURSDO55"
LAB_LEI = "TMLT00LEARNLAB000165"
FILES = ("demo", "kronika", "labs")
WANTED = {
    "tumultd": "healthy",
    "lab-setup": "exited 0",
    "labs": "healthy",
    "shop": "healthy",
}
LESSONS = ("baseline", "tail", "soak", "saturation", "fault", "regression", "slo")
# The status each lesson leaves in its journal, and so in Krönika.
NATIVE = {
    "baseline": "completed",
    "tail": "deviated",
    "soak": "deviated",
    "saturation": "deviated",
    "fault": "deviated",
    "regression": "completed",
    "slo": "deviated",
}
# The one SLO of the shop, and what tumult slo check says of the run of each
# lesson: only the SLO lesson has a probe that buys, and its load past the
# queue misses the target.
SLO = "lab-checkout-availability"
SLO_RESULTS = {lesson: "nothing_to_judge" for lesson in LESSONS} | {"slo": "missed"}
# The SLO of each lab target that the demo stack saves in Krönika, with the
# function of Tumult Learning Lab it is for.
LAB_SLOS = {
    "lab-checkout-availability": "lab-0001",
    "lab-orders-availability": "lab-0002",
    "lab-teaching-api-availability": "lab-0003",
}
# The comparison of the regression lesson, as the lab asks tumult perf for it.
PERF = "/api/perf/shop?env=lab&baseline=1.0.0&candidate=1.1.0"
LAB_MINIMUMS = "&min_runs=1&min_samples=10"
# The last lesson, the page of Krönika it links to, and the row it reads.
ART9 = "art9"
DORA_PAGE = f"/scores?view=dora&lei={LAB_LEI}"
ART9_ROW = "rts1774.art9"
# What a run counts for in the row: a deviated run is a failed test, and the
# house counts a failed test at half of one that passed.
COUNTS_FOR = {"completed": ("passed", 1.0), "deviated": ("failed", 0.5)}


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
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar())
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

    def run(self, *args, timeout=120):
        return subprocess.run(
            self.compose + list(args),
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )

    def services(self):
        """Each container of the project by service: its row of `ps`."""
        out = self.run("ps", "-a", "--format", "json").stdout.strip()
        if out.startswith("["):
            rows = json.loads(out)
        else:
            rows = [json.loads(line) for line in out.splitlines() if line.strip()]
        return {row["Service"]: row for row in rows}

    def request(self, url, body=None, token=None, opener=None, origin=None):
        """The status and the JSON answer of a request."""
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(url, data=data)
        if data is not None:
            request.add_header("Content-Type", "application/json")
        if origin:
            request.add_header("Origin", origin)
        if token:
            request.add_header("Authorization", "Bearer " + token)
        try:
            with (opener or urllib.request.build_opener()).open(
                request, timeout=30
            ) as answer:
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

    def lab(self, path, body=None):
        """A request to the performance lab as a browser on this machine sends it."""
        origin = SHELL if body is not None else None
        return self.request(LAB + path, body, opener=self.browser, origin=origin)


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
    shop = stack.services().get("shop", {})
    published = [
        f"{entry['URL']}:{entry['PublishedPort']}"
        for entry in shop.get("Publishers") or []
        if entry.get("PublishedPort")
    ]
    stack.line(not published, f"the shop publishes no port ({published})")


def check_shell(stack):
    status, labs = stack.request(SHELL + "/api/labs")
    paths = [lab.get("path") for lab in labs.get("labs", [])]
    stack.line(
        status == 200 and "perf/" in paths,
        f"the labs shell lists the performance lab at /perf/ ({paths})",
    )
    status, page = stack.request(LAB + "/")
    stack.line(
        status == 200 and "Performance Lab" in page.get("text", ""),
        f"the shell serves the page of the lab at /perf/ ({status})",
    )
    _, health = stack.lab("/api/status")
    stack.line(
        health.get("engine", {}).get("available") is True
        and health.get("target") == {"healthy": True},
        f"the lab has Tumult and the shop ready ({health})",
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


def state_of_lesson(stack, lesson_id):
    _, lessons = stack.lab("/api/lessons")
    states = {item["id"]: item["state"] for item in lessons.get("lessons", [])}
    return states.get(lesson_id)


def slo_check_problem(lesson_id, record):
    """Why the line of the SLO check of the run of `lesson_id` is not what
    the lab writes for it; None when it is."""
    check = record.get("slo_check")
    if not isinstance(check, dict):
        return "the run has no SLO check"
    want = SLO_RESULTS[lesson_id]
    if check.get("slo") != SLO:
        return f"the SLO check names {check.get('slo')}, not {SLO}"
    if check.get("result") != want:
        return (
            f"tumult slo check says {check.get('result')}, not {want}: "
            f"{check.get('words')}"
        )
    if not check.get("words") or not str(check.get("command")).startswith(
        "tumult slo check "
    ):
        return f"the SLO check has no words or no command ({check})"
    return None


def run_lesson(stack, lesson_id, timeout_s):
    """Predict, run the lesson through the shell; its finished record, or None."""
    # The browser part ran the first lesson already, so it may be done.
    state = state_of_lesson(stack, lesson_id)
    stack.line(
        state in {"new", "tried", "done"},
        f"{lesson_id}: the lesson is open before its run ({state})",
    )
    # One call starts the run with the prediction of the learner.
    status, run = stack.lab(f"/api/lessons/{lesson_id}/runs", {"choice": 0})
    if not stack.line(status == 202, f"{lesson_id}: the lesson starts ({status})"):
        return None
    stack.line(
        (run.get("prediction") or {}).get("choice") == 0,
        f"{lesson_id}: the run holds the prediction from its start "
        f"({run.get('prediction')})",
    )
    record = wait_for(stack, run["id"], timeout_s)
    # A run ends once the shop is back, so the next lesson finds it listening.
    _, shop = stack.lab("/api/shop")
    stack.line(
        shop.get("healthy") is True and shop.get("build") == "1.0.0",
        f"{lesson_id}: the shop answers on build 1.0.0 as soon as the run ends "
        f"({shop})",
    )
    failed = [
        check["fact"] for check in record.get("checks") or [] if not check["passed"]
    ]
    stack.line(
        record.get("status") == "completed" and record.get("checks") and not failed,
        f"{lesson_id}: every check of the lesson passed ({record.get('status')}, "
        f"failed {failed}: {record.get('explanation')})",
    )
    stack.line(
        record.get("native_status") == NATIVE[lesson_id],
        f"{lesson_id}: the journal says {NATIVE[lesson_id]} ({record.get('native_status')})",
    )
    problem = slo_check_problem(lesson_id, record)
    stack.line(
        problem is None,
        f"{lesson_id}: the verdict says what the run did to the SLO of the shop "
        f"({problem or (record.get('slo_check') or {}).get('words')})",
    )
    load = record.get("load") or {}
    print(
        f"     {lesson_id}: {load.get('requests')} checkouts, "
        f"{load.get('rps')} a second, p50 {load.get('p50_ms')} ms, "
        f"p95 {load.get('p95_ms')} ms, p99 {load.get('p99_ms')} ms, "
        f"errors {load.get('error_rate')}, {len(load.get('windows') or [])} windows",
        flush=True,
    )
    prediction = record.get("prediction") or {}
    stack.line(
        isinstance(prediction.get("right"), bool) and bool(prediction.get("answer")),
        f"{lesson_id}: the prediction is judged once the run ends ({prediction.get('right')})",
    )
    stack.line(
        state_of_lesson(stack, lesson_id) == "done",
        f"{lesson_id}: the lesson is done after its run",
    )
    return record


def check_saved(stack, lesson_id, record):
    """The run says it is saved, and Krönika holds it in the environment lab."""
    kronika = record.get("kronika") or {}
    url = kronika.get("url", "")
    run_id = url.rsplit("/", 1)[-1]
    stack.line(
        kronika.get("saved") is True
        and url.startswith(f"http://localhost:{stack.port}/experiments/"),
        f"{lesson_id}: the run says Saved in Krönika with a link ({kronika})",
    )
    status, detail = stack.ask(f"/api/experiments/{run_id}")
    experiment = detail.get("experiment") or {}
    stack.line(
        status == 200
        and experiment.get("target_environment") == "lab"
        and str(experiment.get("name", "")).startswith(f"lab perf {lesson_id} "),
        f"{lesson_id}: Krönika holds the run in the environment lab under a lab "
        f"title ({status}, {experiment.get('name')}, "
        f"{experiment.get('target_environment')})",
    )
    return run_id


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


def check_learning_lab(stack, run_ids):
    for lesson_id, run_id in run_ids.items():
        lab = cited_by(stack, LAB_LEI, run_id)
        stack.line(
            bool(lab), f"{lesson_id}: Tumult Learning Lab cites the run in DORA ({lab})"
        )
        demo = cited_by(stack, DEMO_LEI, run_id)
        stack.line(not demo, f"{lesson_id}: Demo Firm does not cite the run ({demo})")


def decided(stack, slo_id):
    """Who saved the first version of an SLO and its status, then who made
    the newest version and its status, from the page of the SLO."""
    _, detail = stack.ask(f"/api/slos/{slo_id}")
    versions = detail.get("versions") or [{}]
    first, newest = versions[-1], versions[0]
    return (
        (first.get("saved_by"), first.get("status")),
        (newest.get("saved_by"), newest.get("status")),
    )


def check_slos(stack, run_ids):
    """Krönika lists the SLO of each lab target, which lab-setup saved, as
    active in the environment lab for a function of Tumult Learning Lab:
    admin saved the draft and reviewer activated it. The user learner sees
    those three and no other. The run of the SLO lesson names what it cost
    the SLO of the shop, and Demo Firm cites no SLO of the labs."""
    status, listed = stack.ask("/api/slos")
    slos = {item.get("id"): item for item in listed.get("slos") or []}
    for slo_id, function in LAB_SLOS.items():
        slo = slos.get(slo_id) or {}
        stack.line(
            status == 200
            and (slo.get("environment"), slo.get("function"), slo.get("status"))
            == ("lab", function, "active"),
            f"Krönika lists the SLO {slo_id} as active in the environment lab for "
            f"{function} ({status}, {slo.get('environment')}, {slo.get('function')}, "
            f"{slo.get('status')})",
        )
        steps = decided(stack, slo_id)
        stack.line(
            steps == (("admin", "draft"), ("reviewer", "active")),
            f"admin saved the SLO {slo_id} and reviewer activated it ({steps})",
        )
    token = learner_token(stack, "perf-lab-proof-slos")
    _, seen = stack.request(stack.kronika + "/api/slos", token=token)
    ids = sorted(item.get("id") for item in seen.get("slos") or [])
    stack.line(
        bool(token) and ids == sorted(LAB_SLOS),
        f"learner sees the three SLOs of the labs and no other ({ids})",
    )
    _, detail = stack.ask(f"/api/experiments/{run_ids.get('slo')}")
    costs = {
        row.get("slo_id"): row
        for row in (detail.get("evidence") or {}).get("slos") or []
    }
    burned = (costs.get(SLO) or {}).get("budget_burned")
    stack.line(
        isinstance(burned, (int, float)) and burned > 0,
        f"slo: Krönika holds what the run cost the SLO {SLO} (budget burned {burned})",
    )
    for slo_id in LAB_SLOS:
        demo = cited_by(stack, DEMO_LEI, slo_id)
        stack.line(not demo, f"Demo Firm cites no SLO {slo_id} ({demo})")


def check_performance(stack):
    status, answer = stack.ask("/api/perf")
    shop = next(
        (item for item in answer.get("targets", []) if item.get("target") == "shop"),
        {},
    )
    stack.line(
        status == 200 and "lab" in (shop.get("environments") or []),
        f"the Performance page of Krönika has the shop in the environment lab ({shop})",
    )
    status, _ = stack.request(stack.kronika + "/performance?target=shop&env=lab")
    stack.line(
        status == 200, f"the link of the lab to the Performance page answers ({status})"
    )


def check_shop_back(stack):
    _, shop = stack.lab("/api/shop")
    stack.line(
        shop.get("build") == "1.0.0" and shop.get("faults") == [],
        f"after the lessons the shop runs build 1.0.0 with no fault ({shop})",
    )


def side_runs(answer, side):
    """The ids of the runs on one side of an answer of /api/perf."""
    details = (answer.get(side) or {}).get("run_details") or []
    return {item.get("experiment_id") for item in details}


def check_regression(stack, record, run_ids):
    """The last lesson: tumult perf in the lab said regressed, with the two
    builds side by side, and Krönika itself says so on the runs of the
    lessons."""
    comparison = record.get("comparison") or {}
    base = comparison.get("baseline") or {}
    new = comparison.get("candidate") or {}
    stack.line(
        (comparison.get("verdict"), comparison.get("exit_code")) == ("regressed", 3),
        f"regression: tumult perf says regressed and exits 3 "
        f"({comparison.get('verdict')}, {comparison.get('exit_code')})",
    )
    sides = (base.get("version"), new.get("version"))
    slower = (new.get("p95_ms") or 0) > 1.2 * (base.get("p95_ms") or float("inf"))
    stack.line(
        sides == ("1.0.0", "1.1.0") and slower,
        f"regression: the run shows build 1.0.0 and build 1.1.0 side by side, the "
        f"new one slower ({base}, {new})",
    )
    words = comparison.get("words") or ""
    stack.line(
        words.startswith("Regressed. Build 1.1.0 is slower than build 1.0.0"),
        f"regression: the verdict is said in words ({words})",
    )
    status, answer = stack.ask(PERF + LAB_MINIMUMS)
    stack.line(
        status == 200 and answer.get("verdict") == "regressed",
        f"regression: Krönika says regressed for the same pair ({status}, "
        f"{answer.get('verdict')}: {answer.get('reasons')})",
    )
    stack.line(
        run_ids.get("regression") in side_runs(answer, "candidate")
        and run_ids.get("baseline") in side_runs(answer, "baseline"),
        "regression: Krönika compares the run of the lesson with the run of the "
        f"baseline ({side_runs(answer, 'baseline')}, {side_runs(answer, 'candidate')})",
    )
    # Fewer than 3 runs of each build: the defaults of tumult perf and of
    # the Performance page cannot tell, as the how-to says.
    status, answer = stack.ask(PERF)
    stack.line(
        status == 200 and answer.get("verdict") == "inconclusive",
        f"regression: with its defaults Krönika says inconclusive on so few runs "
        f"({status}, {answer.get('verdict')})",
    )


def lessons(stack):
    check_services(stack)
    check_shell(stack)
    _, scenarios = stack.lab("/api/scenarios")
    limits = {item["id"]: item["timeout_s"] for item in scenarios or []}
    run_ids = {}
    records = {}
    for lesson_id in LESSONS:
        record = run_lesson(stack, lesson_id, limits.get(lesson_id, 120) + 60)
        if record is None:
            return
        records[lesson_id] = record
        run_ids[lesson_id] = check_saved(stack, lesson_id, record)
    check_shop_back(stack)
    check_regression(stack, records["regression"], run_ids)
    check_performance(stack)
    check_learning_lab(stack, run_ids)
    check_slos(stack, run_ids)
    check_art9_lesson(stack)
    check_art9_row(stack, run_ids)
    check_art9_elsewhere(stack, run_ids)


def check_art9_lesson(stack):
    """The last lesson opens once the SLO lesson is done, runs nothing, and
    links to the DORA view of Tumult Learning Lab in Krönika."""
    _, lessons = stack.lab("/api/lessons")
    lesson = next(
        (item for item in lessons.get("lessons", []) if item.get("id") == ART9), {}
    )
    stack.line(
        lesson.get("kind") == "read" and lesson.get("state") == "new",
        f"{ART9}: the lesson with no run is open once the SLO lesson is done "
        f"({lesson.get('kind')}, {lesson.get('state')}: {lesson.get('locked')})",
    )
    urls = [item.get("url") for item in lesson.get("reading") or []]
    want = f"http://localhost:{stack.port}{DORA_PAGE}"
    stack.line(urls == [want], f"{ART9}: it links to the DORA view of the lab ({urls})")
    status, answer = stack.lab(f"/api/lessons/{ART9}/runs", {"choice": 0})
    stack.line(
        status == 400 and "runs nothing" in str(answer.get("detail")),
        f"{ART9}: the lab starts no run of it ({status}: {answer.get('detail')})",
    )


def art9_cells(doc):
    """The cells of the Art. 9 row of an article document, by function:
    each record as (run id, outcome, value)."""
    row = next(
        (item for item in doc.get("requirements", []) if item.get("id") == ART9_ROW),
        {},
    )
    return {
        cell.get("entity_id"): [
            (e.get("evidence_id"), e.get("outcome"), e.get("v"))
            for e in cell.get("evidence") or []
        ]
        for cell in row.get("entities") or []
    }, row


def check_art9_row(stack, run_ids):
    """The row of RTS 2024/1774 Art. 9 of Tumult Learning Lab, as the panel
    of the DORA view shows it: each run of the shop for Checkout."""
    status, doc = stack.ask(f"/api/dora/rts1774?lei={LAB_LEI}")
    cells, row = art9_cells(doc)
    stack.line(
        status == 200 and row.get("window_days") == 90,
        f"{ART9_ROW}: Tumult Learning Lab has the row, with a window of 90 days "
        f"({status}, {row.get('window_days')})",
    )
    held = {run_id: (outcome, v) for run_id, outcome, v in cells.get("lab-0001", [])}
    for lesson_id, run_id in run_ids.items():
        want = COUNTS_FOR[NATIVE[lesson_id]]
        stack.line(
            held.get(run_id) == want,
            f"{ART9_ROW}: Checkout (lab-0001) counts the run of {lesson_id} as "
            f"{want[0]}, for {want[1]:.0%} ({held.get(run_id)})",
        )
    others = {
        function: [run_id for run_id, _, _ in records]
        for function, records in cells.items()
        if function != "lab-0001"
    }
    stack.line(
        sorted(others) == ["lab-0002", "lab-0003"] and not any(others.values()),
        f"{ART9_ROW}: Lab orders and Teaching API hold no run of the shop ({others})",
    )


def learner_token(stack, name="perf-lab-proof"):
    """A token `name` of the user learner, made by admin; '' when admin
    cannot."""
    _, users = stack.ask("/api/users")
    learner = next(
        (u["id"] for u in users.get("users", []) if u.get("username") == "learner"),
        "",
    )
    status, minted = stack.request(
        stack.kronika + "/api/tokens",
        {"name": name, "user_id": learner},
        token=stack.admin,
    )
    return minted.get("token", "") if status == 201 else ""


def check_art9_elsewhere(stack, run_ids):
    """The row does not apply to Demo Firm. The user learner, who sees the
    environment lab only and names no legal entity, gets the view of Tumult
    Learning Lab with the row and the runs of the shop. The made-up traffic
    puts the other two functions in that view with no load test, and the
    evidence of the row is still a run of the shop."""
    _, demo = stack.ask(f"/api/dora?lei={DEMO_LEI}")
    na = [item.get("id") for item in (demo.get("na") or {}).get("rows", [])]
    stack.line(
        ART9_ROW in na,
        f"{ART9_ROW}: the row does not apply to Demo Firm, under the simplified "
        f"framework ({demo.get('profile')})",
    )
    token = learner_token(stack)
    if not stack.line(bool(token), "admin gives learner a token for the checks"):
        return
    _, view = stack.request(stack.kronika + "/api/dora", token=token)
    rows = {item.get("id"): item for item in view.get("expectations", [])}
    stack.line(
        view.get("lei") == LAB_LEI and ART9_ROW in rows,
        f"learner, naming no legal entity, reads the DORA view of Tumult Learning "
        f"Lab with the row {ART9_ROW} ({view.get('entity_name')})",
    )
    _, doc = stack.request(stack.kronika + "/api/dora/rts1774", token=token)
    held = {run_id for run_id, _, _ in art9_cells(doc)[0].get("lab-0001", [])}
    stack.line(
        set(run_ids.values()) <= held,
        f"learner sees each run of the shop in the row {ART9_ROW} "
        f"({len(held)} records)",
    )
    row = rows.get(ART9_ROW) or {}
    linked = (row.get("evidence") or {}).get("id")
    stack.line(
        row.get("short") == ["lab-0002", "lab-0003"] and linked in held,
        f"learner opens the evidence of the row {ART9_ROW} from a run of the "
        f"shop, with a gap for the other two functions ({linked}, {row.get('short')})",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage", choices=["lessons"])
    parser.add_argument("--clone", required=True)
    options = parser.parse_args()
    stack = Stack(options.clone)
    lessons(stack)
    sys.exit(1 if stack.failed else 0)


if __name__ == "__main__":
    main()
