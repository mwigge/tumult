#!/usr/bin/env python3
"""The checks of scripts/proof/perf-lab/proof.sh against the running compose
project tumult-demo: the six lessons of the performance lab run in the
labs shell, each passes its checks, and each run lands in Krönika under
Tumult Learning Lab. The last lesson compares two builds with tumult perf:
its verdict is regressed, and Krönika itself says so on the runs of the
lessons.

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
SHELL = "http://127.0.0.1:8088"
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
LESSONS = ("baseline", "tail", "soak", "saturation", "fault", "regression")
# The status each lesson leaves in its journal, and so in Krönika.
NATIVE = {
    "baseline": "completed",
    "tail": "deviated",
    "soak": "deviated",
    "saturation": "deviated",
    "fault": "deviated",
    "regression": "completed",
}
# The comparison of the last lesson, as the lab asks tumult perf for it.
PERF = "/api/perf/shop?env=lab&baseline=1.0.0&candidate=1.1.0"
LAB_MINIMUMS = "&min_runs=1&min_samples=10"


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
