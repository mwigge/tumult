#!/usr/bin/env python3
"""The checks of scripts/proof/chaos-lab/proof.sh, against a running chaos lab.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails.

    check.py standalone --url URL --clone PATH --project NAME
    check.py restarted --url URL
    check.py stack --url http://127.0.0.1:8088/chaos/ --clone PATH

standalone: the lab of chaos-lab/docker-compose.yml runs the pinned Tumult
release, publishes its port on 127.0.0.1 only, mounts no Docker socket and
lists its four lessons. restarted: after chaos-lab/tests/browser_live.py and
restart_live.py, the progress, the judged prediction and the line of the
SLO check are still there: the latency run missed the SLO of the teaching
API. stack: the chaos lab at /chaos/ of the demo stack runs the Tumult of
this tree, and after browser_live.py its lesson is done, its prediction
judged, its SLO check missed and its run saved in Krönika.
"""

import argparse
import http.cookiejar
import json
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

LESSONS = ["latency", "http-errors", "cache-outage", "db-timeout"]
# The one SLO of the teaching API: the fault of the latency lesson breaks the
# probe steady, so its run misses it.
SLO = "lab-teaching-api-availability"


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


class Lab:
    """A browser session of the lab at `url`, and the checks that ran."""

    def __init__(self, url):
        self.url = url.rstrip("/")
        jar = http.cookiejar.CookieJar()
        self.browser = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(jar)
        )
        self.failed = 0

    def line(self, ok, text):
        print(("ok   " if ok else "FAIL ") + text, flush=True)
        if not ok:
            self.failed += 1
        return ok

    def get(self, path):
        """The status and the JSON body of a GET, as a browser sends it."""
        try:
            with self.browser.open(self.url + path, timeout=15) as answer:
                return answer.status, json.loads(answer.read().decode())
        except urllib.error.HTTPError as error:
            return error.code, {"text": error.read().decode()}
        except (OSError, ValueError) as error:
            return 0, {"text": str(error)}


def compose(project, *args):
    ran = subprocess.run(
        ["docker", "compose", "-p", project, *args],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    return (ran.stdout + ran.stderr).strip()


def pinned_version(clone):
    text = (Path(clone) / "chaos-lab/scripts/install_tumult.py").read_text()
    return re.search(r'^VERSION = "([^"]+)"', text, re.M)[1]


def workspace_version(clone):
    cargo = (Path(clone) / "Cargo.toml").read_text()
    section = cargo.split("[workspace.package]", 1)[1]
    return re.search(r'^version = "([^"]+)"', section, re.M)[1]


def services(project):
    out = compose(project, "ps", "-a", "--format", "json")
    if out.startswith("["):
        rows = json.loads(out)
    else:
        rows = [json.loads(line) for line in out.splitlines() if line.startswith("{")]
    return {row["Service"]: row for row in rows}


def check_engine(lab, version):
    status, body = lab.get("/api/status")
    lab.line(
        status == 200
        and body.get("engine") == {"available": True, "version": f"tumult {version}"}
        and body.get("target") == {"healthy": True},
        f"the lab runs Tumult {version} and its teaching API is ready "
        f"({body.get('engine')}, {body.get('target')})",
    )


def check_lessons(lab, wanted):
    """The lessons in order, each in the state `wanted` names, if any."""
    status, body = lab.get("/api/lessons")
    lessons = body.get("lessons", [])
    states = {lesson["id"]: lesson["state"] for lesson in lessons}
    lab.line(
        status == 200
        and body.get("lab") == "chaos"
        and [lesson["id"] for lesson in lessons] == LESSONS,
        f"api/lessons lists the four lessons of the chaos lab in order ({status})",
    )
    for lesson, state in wanted.items():
        lab.line(
            states.get(lesson) == state,
            f"the lesson {lesson} reads {state} ({states.get(lesson)})",
        )


def check_judged_run(lab, kronika):
    """A completed latency run: deviated, its prediction judged right."""
    _, runs = lab.get("/api/runs")
    done = [
        run
        for run in runs
        if isinstance(run, dict)
        and run.get("scenario_id") == "latency"
        and run.get("status") == "completed"
    ]
    if not lab.line(bool(done), f"a completed latency run is saved ({len(done)})"):
        return
    run = done[0]
    lab.line(
        run.get("native_status") == "deviated" and run.get("verdict") == "deviated",
        f"its journal and its verdict read deviated ({run.get('native_status')}, "
        f"{run.get('verdict')})",
    )
    lab.line(
        run.get("estimate") == {"expected_outcome": "deviated", "accuracy": 1.0},
        f"its prediction is the estimate of the run, judged right ({run.get('estimate')})",
    )
    problem = slo_line_problem(run, SLO, ("missed",))
    lab.line(
        problem is None,
        "its verdict says the run missed the SLO of the teaching API "
        f"({problem or run['slo_check']['words']})",
    )
    if kronika:
        saved = (run.get("kronika") or {}).get("saved")
        lab.line(saved is True, f"the run is saved in Krönika ({run.get('kronika')})")


def check_standalone(lab, clone, project):
    version = pinned_version(clone)
    shown = compose(project, "exec", "-T", "lab", "tumult", "--version")
    lab.line(
        shown == f"tumult {version}",
        f"the lab image has the pinned Tumult {version} ({shown})",
    )
    rows = services(project)
    for name in ("lab", "target"):
        row = rows.get(name, {})
        published = sorted(
            f"{entry['URL']}:{entry['PublishedPort']}"
            for entry in row.get("Publishers") or []
            if entry.get("PublishedPort")
        )
        if name == "lab":
            lab.line(
                len(published) == 1 and published[0].startswith("127.0.0.1:"),
                f"lab publishes one port, on 127.0.0.1 ({published})",
            )
        else:
            lab.line(not published, f"target publishes no port ({published})")
        mounts = subprocess.run(
            ["docker", "inspect", "-f", "{{json .Mounts}}", row.get("ID", "none")],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        ).stdout
        lab.line("docker.sock" not in mounts, f"{name} has no Docker socket")
    check_engine(lab, version)
    check_lessons(lab, {lesson: "new" for lesson in LESSONS})


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("phase", choices=["standalone", "restarted", "stack"])
    parser.add_argument("--url", required=True)
    parser.add_argument("--clone")
    parser.add_argument("--project")
    args = parser.parse_args()
    lab = Lab(args.url)
    if args.phase == "standalone":
        check_standalone(lab, args.clone, args.project)
    elif args.phase == "restarted":
        check_lessons(lab, {"latency": "done", "db-timeout": "tried"})
        check_judged_run(lab, kronika=False)
    else:
        check_engine(lab, workspace_version(args.clone))
        check_lessons(lab, {"latency": "done", "db-timeout": "tried"})
        check_judged_run(lab, kronika=True)
    print(f"{lab.failed} check(s) failed" if lab.failed else "PASS", flush=True)
    sys.exit(1 if lab.failed else 0)


if __name__ == "__main__":
    main()
