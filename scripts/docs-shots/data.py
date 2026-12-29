#!/usr/bin/env python3
"""Add the data the docs pictures show to the seeded docs daemon.

stack.py calls group_<name> before it takes the pictures of that group of
shots.json. Each reads the stack of this run from <work>/stack.json, and
stack.py keeps the ids it returns in <work>/ids.json, for the routes.

The steps of group_docs, in order:
  1. performance  four builds of a loopback checkout service, three soak
                  runs of each with the tumult CLI on this host, and a stored
                  verdict after each new build
  2. queue        two message-queue experiments, so the Star Map focus on
                  the queue has neighbours
  3. risk         one accepted risk on the Resilience page
  4. governed     a definition bound to env dev, two runs that admin asked
                  for and that wait, one in env demo and one in env prod,
                  and a run that bob approved and that runs until the
                  pictures stop it
  5. schedules, webhooks and a third user
  6. the HTML report of the last soak run, for the report picture
  7. dr           three DR runs of config-service with the tumult CLI
                  against a lab of files: one restores a backup and
                  measures its RTO and RPO, one does not recover and one
                  sees no outage. Then DR exercises run by hand at earlier
                  dates, tagged with the plan scenarios they tested, signed
                  off by a second person, a failover drill of config-db that
                  fulfils its plan with steps, actions, a file and a
                  sign-off, and a planned backup
  8. reports      an executive digest, a DORA evidence pack and the two DR
                  reports, with the HTML of the last three for the report
                  pictures

group_signals sends alerts, and waits for the incidents of the two stand-ins
that stack.py connects the daemon to.

group_late adds what would change the pictures before it: a run that names
an SLO, runs that the daemon refuses, a run whose rollback fails, a plugin of
an admin, a change that asks for a re-test, calls to external peers, a
register of information and a robustness run: checkout under a spike.

The CLI runs with a HOME and a lake of its own inside the work dir, so it
never reads or writes the lake of the person who runs it.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PROOF = ROOT / "scripts/proof/rip-phase4"
EXPERIMENTS = HERE / "experiments"
DEMO_EXPERIMENTS = ROOT / "demo/kronika/experiments"
GOVERNED = EXPERIMENTS / "mq-consumer-pause.toon"
# The checkout builds: version and the arguments of the loopback service
# (delay in ms, then optionally every n-th request slow by m ms).
BUILDS = (
    ("1.0.0", ("2",)),
    ("1.1.0", ("40",)),
    ("1.2.0", ("2",)),
    ("1.3.0", ("3", "6", "60")),
)
SOAKS_PER_BUILD = 3
# How long the stopped run holds its fault before it would end by itself.
# The pictures stop it long before.
STOP_HOLD_S = "900"
DAY_NS = 86_400 * 10**9
MINUTE_NS = 60 * 10**9
# The DR exercises of the demo targets that people ran by hand: name, type,
# target, days ago, recovery time, RTO, RPO and the data lost, in seconds.
DR_EXERCISES = (
    ("storage restore from backup", "restore", "storage", 350, 1800, 3600, 900, 300),
    ("config-db failover", "failover", "config-db", 300, 540, 900, 60, 20),
    ("config-service restore drill", "restore", "config-service", 90, 25, 30, 5, 3),
    ("api-worker queue restore", "restore", "api-worker", 60, 1500, 1800, 300, 120),
    ("message-queue restore", "restore", "message-queue", 45, 2400, 1800, 300, 60),
    ("batch-worker attack drill", "drill", "batch-worker", 400, 1200, 900, None, None),
)
# The plan scenarios of RTS 2024/1774 that some of them tested.
SCENARIOS = {
    "api-worker queue restore": ["backup_restore"],
    "message-queue restore": ["backup_restore"],
    "batch-worker attack drill": ["cyber_attack"],
}
# The DR runs of config-service, in this order: the last one is the newest
# DR test of the register, and a run that sees no outage is none.
DR_RUNS = ("dr-config-replica-kill", "dr-config-zone-loss", "dr-config-restore")


def log(message: str) -> None:
    sys.stdout.write(f"   data: {message}\n")
    sys.stdout.flush()


class Api:
    """The JSON API of the docs daemon, as one bearer token."""

    def __init__(self, url: str, token: str):
        self.url = url
        self.token = token

    def send(
        self,
        method: str,
        path: str,
        data: bytes | None = None,
        kind: str = "application/json",
    ) -> str:
        """The text of the answer; an answer that is not 2xx ends the run."""
        request = urllib.request.Request(
            self.url + path,
            data=data,
            method=method,
            headers={"Authorization": f"Bearer {self.token}", "content-type": kind},
        )
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return response.read().decode()
        except urllib.error.HTTPError as error:
            detail = error.read().decode(errors="replace")[:400]
            raise SystemExit(
                f"{method} {path} -> HTTP {error.code}: {detail}"
            ) from None

    def call(self, method: str, path: str, body: dict | None = None) -> dict:
        data = None if body is None else json.dumps(body).encode()
        text = self.send(method, path, data)
        return json.loads(text) if text.strip() else {}

    def get(self, path: str) -> dict:
        return self.call("GET", path)

    def post(self, path: str, body: dict | None = None) -> dict:
        return self.call("POST", path, body if body is not None else {})

    def upload(self, path: str, data: bytes) -> dict:
        """The bytes of one file as the body, as the attachment route takes it."""
        return json.loads(self.send("POST", path, data, "application/octet-stream"))


class Stack:
    """The stack of this run, as shoot.sh wrote it."""

    def __init__(self, work: Path):
        self.work = work
        stack = json.loads((work / "stack.json").read_text(encoding="utf-8"))
        self.url = stack["url"]
        self.grpc = stack["grpc"]
        # Only the docs daemon has these: see stack.py.
        self.policy = Path(stack.get("policy", ""))
        self.target_port = stack.get("target_port")
        self.token = stack["token"]
        self.ingest_token = stack["ingest_token"]
        self.password = stack["password"]
        self.tumult = stack["tumult"]
        self.admin = Api(self.url, self.token)
        self.home = work / "home"
        self.home.mkdir(exist_ok=True)

    def cli_env(self) -> dict:
        """The environment of the tumult CLI: a private HOME and lake, and the
        docs daemon for the journal import and the telemetry."""
        env = dict(os.environ)
        env.update(
            # The run logs the user that started it; the pictures show no
            # name of the machine they were taken on.
            USER="docs",
            LOGNAME="docs",
            HOME=str(self.home),
            TUMULT_LAKE_PATH=str(self.home / "lake.duckdb"),
            TUMULT_DAEMON_URL=self.url,
            TUMULT_DAEMON_TOKEN=self.token,
            TUMULT_OTEL_ENABLED="true",
            OTEL_EXPORTER_OTLP_ENDPOINT=self.grpc,
            OTEL_EXPORTER_OTLP_HEADERS=f"authorization=Bearer {self.ingest_token}",
            OTEL_SERVICE_NAME="tumult",
        )
        # A step looks in the system folders only, so the load names its oha.
        oha = shutil.which("oha")
        if oha:
            env["TUMULT_OHA_BINARY"] = oha
        return env

    def run(self, toon: Path, journal: Path, *args: str) -> int:
        """One `tumult run`. A deviated run is data too, so a non-zero exit
        is logged and returned. A run that left no journal ends the pass."""
        out = journal.with_suffix(".out")
        command = [self.tumult, "run", str(toon), "--journal-path", str(journal)]
        command += ["--force", *args]
        with out.open("w", encoding="utf-8") as handle:
            code = subprocess.run(
                command,
                env=self.cli_env(),
                stdout=handle,
                stderr=subprocess.STDOUT,
                check=False,
            ).returncode
        log(f"run {toon.stem} -> exit {code}")
        if not journal.is_file():
            said = out.read_text(encoding="utf-8", errors="replace")
            raise SystemExit(f"{toon.name} did not run:\n{said[-1500:]}")
        return code


def wait_ready(port: int) -> None:
    for _ in range(100):
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/ready", timeout=1):
                return
        except OSError:
            time.sleep(0.1)
    raise SystemExit(f"the checkout service on port {port} did not start")


def emit_deploy(stack: Stack, version: str) -> None:
    """One server span of the new build, the way its own SDK would send it."""
    span = subprocess.run(
        [sys.executable, str(PROOF / "otlp_span.py"), "checkout", version, "demo"],
        capture_output=True,
        check=True,
    ).stdout
    request = urllib.request.Request(
        stack.url + "/v1/traces",
        data=span,
        method="POST",
        headers={
            "content-type": "application/x-protobuf",
            "Authorization": f"Bearer {stack.ingest_token}",
        },
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        log(f"deploy span of checkout {version} -> HTTP {response.status}")


def performance(stack: Stack) -> Path:
    """Soak runs of four checkout builds and a stored verdict per new build.
    Returns the journal of the last soak run."""
    soak = EXPERIMENTS / "checkout-soak.toon"
    runs = stack.work / "perf"
    runs.mkdir(exist_ok=True)
    port = stack.target_port
    journal = runs / "none"
    for number, (version, args) in enumerate(BUILDS):
        with (runs / f"service-{version}.log").open("w") as service_log:
            service = subprocess.Popen(
                [sys.executable, str(PROOF / "target.py"), str(port), *args],
                stdout=service_log,
                stderr=subprocess.STDOUT,
            )
        try:
            wait_ready(port)
            emit_deploy(stack, version)
            time.sleep(5)
            for soak_number in range(1, SOAKS_PER_BUILD + 1):
                journal = runs / f"checkout-{version}-{soak_number}.journal.toon"
                stack.run(soak, journal, "--var", f"port={port}")
            time.sleep(5)
        finally:
            service.terminate()
            service.wait(timeout=10)
        if number == 0:
            continue
        verdict = subprocess.run(
            [stack.tumult, "perf", "checkout", "--env", "demo", "--store"]
            + ["--fail-on", "never"],
            env=stack.cli_env(),
            capture_output=True,
            text=True,
            check=False,
        )
        log(f"perf verdict after checkout {version} -> exit {verdict.returncode}")
        if verdict.returncode != 0:
            raise SystemExit(verdict.stdout + verdict.stderr)
    return journal


def queue(stack: Stack) -> None:
    for name in ("mq-broker-restart", "mq-backlog-drain"):
        journal = stack.work / f"{name}.journal.toon"
        stack.run(EXPERIMENTS / f"{name}.toon", journal)


def accept_risk(stack: Stack) -> None:
    risks = stack.admin.get("/api/risks")["risks"]
    found = [
        risk["id"]
        for risk in risks
        if risk["rule"] == "no_readiness_probe" and "config-service" in risk["subject"]
    ]
    if not found:
        raise SystemExit("no readiness-probe risk of config-service to accept")
    stack.admin.post(
        f"/api/risks/{found[0]}/suppress",
        {
            "reason": "Accepted until the config-service chart adds a readiness"
            " probe (planned next sprint)",
            "expires_in_days": 14,
        },
    )
    log("accepted one risk of config-service")


def bind(stack: Stack, registry_id: str, hold: str) -> None:
    """Allow the definition in env demo with this hold_s, as an admin does
    with one click (see seed-gameday.sh of the demo)."""
    stack.admin.post(
        "/api/bindings",
        {"registry_id": registry_id, "env": "demo", "vars": {"hold_s": hold}},
    )
    log(f"allowed {registry_id} in env demo for hold_s {hold}")


def user_id(stack: Stack, name: str) -> str:
    users = stack.admin.get("/api/users")["users"]
    return next(user["id"] for user in users if user["username"] == name)


def as_user(stack: Stack, name: str) -> Api:
    """The API as another user, with a token of that user."""
    minted = stack.admin.post(
        "/api/tokens", {"name": f"{name} approvals", "user_id": user_id(stack, name)}
    )
    return Api(stack.url, minted["token"])


def approver(stack: Stack) -> Api:
    """The API as bob, the approver the demo seed creates."""
    return as_user(stack, "bob")


def request_run(asker: Api, registry_id: str, env: str, values: dict) -> str:
    """Ask for a run of the plan that the dry run says, as the page does."""
    plan = {"registry_id": registry_id, "env": env, "vars": values}
    return asker.post("/api/runs", plan)["run_id"]


def approve(who: Api, run_id: str, note: str) -> None:
    """Approve a run as one who did not ask for it, for exactly the plan and
    the tools of its request."""
    request = who.get(f"/api/runs/{run_id}")["approval"]["request"]
    who.post(
        f"/api/runs/{run_id}/approve",
        {"note": note, "pin": request["pin_hash"], "binding": request["binding"]},
    )


def wait_state(stack: Stack, run_id: str, wanted: str) -> None:
    state = ""
    for _ in range(120):
        state = stack.admin.get(f"/api/runs/{run_id}")["run"]["state"]
        if state == wanted:
            return
        time.sleep(1)
    raise SystemExit(f"run {run_id} is {state}, not {wanted}")


def governed(stack: Stack) -> dict:
    toon = GOVERNED.read_text(encoding="utf-8")
    # The definition keeps its ${hold_s}; validation needs one value for it.
    registry_id = register(stack, toon, {"hold_s": "30"})
    bind(stack, registry_id, "30")
    # The run that the pictures stop has a title of its own: the page
    # Approvals names each allowed test by its title.
    title = "title: message-queue consumer pause, orders queue up and drain"
    if title not in toon:
        raise SystemExit(f"{GOVERNED.name} has another title")
    held = toon.replace(
        title, "title: message-queue consumer pause, held until a person stops it"
    )
    held_id = register(stack, held, {"hold_s": STOP_HOLD_S})
    bind(stack, held_id, STOP_HOLD_S)
    # These values of hold_s are bound to no environment, so each run is tier
    # T3 and waits for an administrator. admin asked for both: outside
    # production admin may approve it alone, in production only another
    # administrator can.
    own = request_run(stack.admin, registry_id, "demo", {"hold_s": "180"})
    prod = request_run(stack.admin, registry_id, "prod", {"hold_s": "240"})
    second_admin(stack)
    log(f"runs {own} (demo) and {prod} (prod) wait for approval")
    return {
        "registry.governed": registry_id,
        "registry.held": held_id,
        "run.pending": own,
        "run.pending.prod": prod,
    }


def running(stack: Stack, registry_id: str) -> str:
    """A run that holds its fault until it is stopped. Its test is allowed in
    demo and its fault ends by itself, so it starts without an approval."""
    run_id = request_run(stack.admin, registry_id, "demo", {"hold_s": STOP_HOLD_S})
    wait_state(stack, run_id, "running")
    log(f"run {run_id} is running")
    return run_id


def schedules(stack: Stack, registry_id: str) -> None:
    gameday = stack.admin.get("/api/registry")["definitions"]
    worker = next(e["id"] for e in gameday if e["name"].startswith("worker-process"))
    for name, registry, interval, hold in (
        ("nightly consumer pause", registry_id, 86400, "30"),
        ("weekly worker kill", worker, 604800, None),
    ):
        body = {
            "name": name,
            "registry_id": registry,
            "interval_s": interval,
            "env": "demo",
        }
        if hold:
            body["vars"] = {"hold_s": hold}
        stack.admin.post("/api/schedules", body)
    log("created two schedules")


def webhooks(stack: Stack) -> None:
    # Hosts under the reserved .example name. One sink is off and the other
    # listens only for events this session never makes, so nothing is sent.
    made = stack.admin.post(
        "/api/webhooks",
        {"name": "chat-ops", "url": "https://chat.example/hooks/tumult"},
    )
    stack.admin.post(
        "/api/webhooks",
        {
            "name": "incident-tool",
            "url": "https://incidents.example/api/tumult",
            "events": ["rejected", "overridden"],
        },
    )
    stack.admin.post(f"/api/webhooks/{made['id']}/enable", {"enabled": False})
    log("created two webhooks, one of them off")


def third_user(stack: Stack) -> None:
    stack.admin.post(
        "/api/users",
        {"username": "erin", "password": stack.password, "role": "operator"},
    )
    log("created erin, an operator")


def reports(stack: Stack, drill: str) -> None:
    """The reports of the Reports page. The HTML of the evidence pack, the DR
    test report of config-service, the DR exercise report of the failover
    drill of config-db and the testing year report of cif-0001 goes to the
    work dir, for the report pictures."""
    stack.admin.post(
        "/api/reports/v2/generate", {"type": "executive-digest", "period": "7d"}
    )
    for name, body in (
        (
            "report-evidence-pack",
            {"type": "evidence-pack", "period": "30d", "framework": "dora"},
        ),
        ("report-dr-test", {"type": "dr-test", "target": "config-service"}),
        ("report-dr-exercise", {"type": "dr-exercise", "record_id": drill}),
        ("report-testing-year", {"type": "testing-year", "function": "cif-0001"}),
    ):
        made = stack.admin.post("/api/reports/v2/generate", body)
        page = stack.admin.send("GET", f"/api/reports/v2/{made['doc_id']}/html")
        (stack.work / f"{name}.html").write_text(page, encoding="utf-8")
    log(
        "generated an executive digest, a DORA evidence pack, two DR reports"
        " and a testing year report"
    )


def html_report(stack: Stack, journal: Path, name: str = "report.html") -> None:
    out = stack.work / name
    subprocess.run(
        [stack.tumult, "report", str(journal), "--output", str(out)],
        env=stack.cli_env(),
        check=True,
        capture_output=True,
    )
    log(f"wrote the HTML report of {journal.name}")


def dr_runs(stack: Stack) -> None:
    """Three DR runs of config-service with the tumult CLI. Each run makes
    its store with tumult-rehearsal in the folder of the run. The DR view
    must then hold the verdicts the pictures show."""
    for name in DR_RUNS:
        journal = stack.work / f"{name}.journal.toon"
        stack.run(EXPERIMENTS / f"{name}.toon", journal)
    wanted = {"met", "not_recovered", "not_measured"}
    found: set[str] = set()
    for _ in range(30):
        view = stack.admin.get("/api/dr?target=config-service&environment=demo")
        runs = [t for t in view["tests"] if t.get("origin") == "automated"]
        found = {t.get("verdict") for t in runs}
        measured = [t for t in runs if t.get("rpo_measured_s") is not None]
        if wanted <= found and measured:
            log(f"DR runs of config-service: {', '.join(sorted(found))}")
            return
        time.sleep(1)
    raise SystemExit(f"the DR view of config-service has {sorted(found)}, not {wanted}")


def signed_off(stack: Stack, bob: Api, made: dict) -> str:
    """Submit a record that admin entered, and sign it off as bob."""
    stack.admin.post(f"/api/manual/experiments/{made['id']}/submit")
    bob.post(
        f"/api/manual/experiments/{made['id']}/verify",
        {"note": "checked the runbook log"},
    )
    return made["id"]


def exercises(stack: Stack, bob: Api, now: int) -> None:
    """DR exercises that admin enters and bob signs off, at earlier dates."""
    for name, kind, target, days, recovery, rto, rpo, lost in DR_EXERCISES:
        made = stack.admin.post(
            "/api/manual/experiments",
            {
                "experiment_name": name,
                "exercise_type": kind,
                "executed_at_ns": now - days * DAY_NS,
                "hypothesis": f"{target} is back within its RTO",
                "method": "Follow the DR runbook against the demo stack",
                "outcome_status": "passed" if recovery <= rto else "failed",
                "hypothesis_met": recovery <= rto,
                "target_system": target,
                "target_environment": "demo",
                "recovery_time_s": recovery,
                "rto_target_s": rto,
                "rpo_target_s": rpo,
                "rpo_measured_s": lost,
                "data_verified": True if lost is not None else None,
                "scenarios": SCENARIOS.get(name, []),
                "attestation": "I attest this record reflects the exercise as run.",
            },
        )
        signed_off(stack, bob, made)


def drill(stack: Stack, bob: Api, now: int) -> str:
    """The failover drill of config-db that fulfils its plan: the people,
    the steps, the actions with their owners and severity, an external
    tester, a runbook log as a file, and the sign-off of bob."""
    ran = now - 20 * DAY_NS
    plan = stack.admin.post(
        "/api/manual/plans",
        {
            "name": "config-db yearly failover",
            "exercise_type": "failover",
            "target_system": "config-db",
            "target_environment": "demo",
            "scope": "Promote the standby config database by the runbook",
            "owner": "admin",
            "due_at_ns": now - 10 * DAY_NS,
            "rto_target_s": 900,
            "rpo_target_s": 60,
        },
    )
    step = (
        ("Stop the primary config database", "erin", 0, 1, None),
        ("Promote the standby", "erin", 1, 7, "waited 4 minutes on a stale lock"),
        ("Check the last changes", "admin", 7, 10, None),
    )
    made = stack.admin.post(
        "/api/manual/experiments",
        {
            "experiment_name": "config-db failover drill",
            "exercise_type": "failover",
            "executed_at_ns": ran,
            "hypothesis": "The standby takes over within 15 minutes and loses"
            " at most a minute of changes",
            "method": "Stop the primary config database, promote the standby by the"
            " runbook and check the last changes",
            "outcome_status": "passed",
            "hypothesis_met": True,
            "findings": "The promote waited 4 minutes on a stale lock."
            " No change was lost.",
            "findings_severity": "medium",
            "target_system": "config-db",
            "target_environment": "demo",
            "recovery_time_s": 420,
            "duration_s": 1800,
            "rto_target_s": 900,
            "rpo_target_s": 60,
            "rpo_measured_s": 10,
            "data_verified": True,
            "plan_id": plan["id"],
            "participants": [
                {"name": "admin", "role": "DR owner"},
                {"name": "erin", "role": "operator"},
            ],
            "steps": [
                {
                    "title": title,
                    "actor": actor,
                    "started_at_ns": ran + start * MINUTE_NS,
                    "ended_at_ns": ran + end * MINUTE_NS,
                    "result": "done",
                    "note": note,
                }
                for title, actor, start, end, note in step
            ],
            "actions": [
                {
                    "title": "Clear the stale lock before a promote",
                    "owner": "erin",
                    "due_at_ns": now + 14 * DAY_NS,
                    "ticket": "OPS-1042",
                    "severity": "medium",
                },
                {
                    "title": "Alert when the standby lags more than 30 s",
                    "owner": "admin",
                    "due_at_ns": now + 30 * DAY_NS,
                    "severity": "low",
                },
            ],
            "tester": {"name": "Recovery Partners Ltd", "kind": "external"},
            "framework_refs": ["dora.art11.6.switchover"],
            "attestation": "I attest this record reflects the exercise as run.",
        },
    )
    log_file = (
        b"10:02 primary stopped\n10:08 standby promoted\n10:12 last changes checked\n"
    )
    stack.admin.upload(
        f"/api/manual/experiments/{made['id']}/attachments?name=failover-log.txt",
        log_file,
    )
    return signed_off(stack, bob, made)


def dr(stack: Stack) -> str:
    """The DR data of the pictures. Returns the id of the failover drill."""
    dr_runs(stack)
    bob = approver(stack)
    now = time.time_ns()
    exercises(stack, bob, now)
    drilled = drill(stack, bob, now)
    stack.admin.post(
        "/api/manual/plans",
        {
            "name": "checkout database backup",
            "exercise_type": "backup",
            "target_system": "checkout",
            "target_environment": "demo",
            "owner": "admin",
            "due_at_ns": now + 20 * DAY_NS,
            "rto_target_s": 600,
            "rpo_target_s": 300,
        },
    )
    log(
        f"entered {len(DR_EXERCISES) + 1} DR exercises, one that fulfils its"
        " plan, and planned a backup"
    )
    return drilled


def newest_run(stack: Stack, prefix: str) -> dict:
    rows = stack.admin.get("/api/experiments?range=24h&limit=500")["experiments"]
    found = [row for row in rows if (row.get("name") or "").startswith(prefix)]
    if not found:
        raise SystemExit(f"no experiment named {prefix}")
    return max(found, key=lambda row: row["started_ns"])


def newest_experiment(stack: Stack, prefix: str) -> str:
    return newest_run(stack, prefix)["id"]


def newest_trace(stack: Stack, prefix: str) -> str:
    return newest_run(stack, prefix)["trace_id"]


def ids(stack: Stack) -> dict:
    gamedays = stack.admin.get("/api/gamedays")["gamedays"]
    return {
        "experiment.cpu": newest_experiment(stack, "host cpu burn"),
        "experiment.soak": newest_experiment(stack, "checkout soak"),
        "experiment.dr": newest_experiment(stack, "config-service restore from"),
        "gameday": gamedays[0]["id"],
        "trace.dr": newest_trace(stack, "config-service restore from"),
        "trace.soak": newest_trace(stack, "checkout soak"),
    }


def second_admin(stack: Stack) -> Api:
    """The API as second-admin, who asked for none of the runs."""
    users = [user["username"] for user in stack.admin.get("/api/users")["users"]]
    if "second-admin" not in users:
        stack.admin.post(
            "/api/users",
            {
                "username": "second-admin",
                "password": stack.password,
                "role": "admin",
            },
        )
    return as_user(stack, "second-admin")


def finish_gameday(stack: Stack) -> None:
    """Approve the steps of the seeded campaign that still wait, until the
    campaign ended. admin launched it, so another administrator does."""
    second = second_admin(stack)
    for _ in range(120):
        runs = stack.admin.get("/api/runs?limit=200")["runs"]
        steps = [run for run in runs if run.get("gameday_id")]
        for run in steps:
            if run["state"] == "pending_approval":
                approve(second, run["id"], "reviewed the step with the platform team")
                log(f"second-admin approved the GameDay step {run['definition_name']}")
        campaigns = [run for run in runs if "Programme" in run["definition_name"]]
        if campaigns and all(run["ended_at_ns"] for run in campaigns):
            return
        time.sleep(2)
    raise SystemExit("the campaign of the seed did not end")


def keep_ids(stack: Stack, found: dict) -> None:
    """Add ids to ids.json."""
    path = stack.work / "ids.json"
    known = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}
    path.write_text(json.dumps({**known, **found}, indent=1), encoding="utf-8")
    log(f"ids: {json.dumps(found)}")


# Restore drill of docs/guides/analytics-guide.md: Lake tour with an outage
# of 2 seconds.
DRILL = """title: Restore drill
kind: dr
target:
  system: orders-db
  environment: lab
rto_target_s: 5

controls[1]:
  - name: keep-the-data
    provider:
      type: script
      plugin: tumult-rehearsal
      function: write-file
      arguments:
        area: orders
        at: before_experiment
        name: data
        text: orders

steady_state_hypothesis:
  title: The data is there
  probes[1]:
    - name: data-present
      activity_type: probe
      provider:
        type: script
        plugin: tumult-rehearsal
        function: file-state
        arguments:
          area: orders
          name: data
      tolerance:
        type: regex
        pattern: "^present$"

method[2]:
  - name: lose-the-data
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: move-file
      arguments:
        area: orders
        from: data
        to: away
    pause_after_s: 2.0
  - name: restore-the-data
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: move-file
      arguments:
        area: orders
        from: away
        to: data
"""
LAKE_PAGE = ROOT / "docs/operate/lake-tables.md"
FAILOVER = ROOT / "dr-lab/tests/journals/failover.journal.toon"


def group_files(stack: Stack) -> None:
    """The experiments of the lake pages, in the folder of the commands, and
    the HTML report of the failover lesson of the DR lab."""
    folder = stack.work / "clone"
    folder.mkdir(exist_ok=True)
    tour = fence(LAKE_PAGE.read_text(encoding="utf-8"), "## Follow one run", "toon")
    (folder / "lake-tour.toon").write_text(tour, encoding="utf-8")
    (folder / "restore-drill.toon").write_text(DRILL, encoding="utf-8")
    html_report(stack, FAILOVER, "report-failover.html")


def group_docs(stack: Stack) -> dict:
    finish_gameday(stack)
    journal = performance(stack)
    queue(stack)
    accept_risk(stack)
    third_user(stack)
    found = governed(stack)
    schedules(stack, found["registry.governed"])
    webhooks(stack)
    html_report(stack, journal)
    reports(stack, dr(stack))
    found.update(ids(stack))
    found["run.stop"] = running(stack, found["registry.held"])
    return found


# --- The group late ---------------------------------------------------------

PLUGIN_PAGE = ROOT / "docs/security/add-a-tool.md"
OTLP = ROOT / "scripts/proof/dora-score/otlp.py"
# The peers that api-worker calls: two of a provider, one of our own and one
# that the register of information does not cover. See PROVIDERS of stack.py.
PEERS = ("card-gateway", "api.stripe.com", "payments-db", "ledger-api")
# A run whose fault fails, and whose rollback fails too: it moves a file that
# is not there.
STUCK = """title: message-queue broker loss, the rollback finds nothing to restore
kind: chaos
target:
  system: message-queue
  technology: queue
  environment: demo
blast_radius: "The broker of the queue, until its rollback puts it back"

method[2]:
  - name: start-the-broker
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: write-file
      arguments:
        area: queue
        name: broker
        text: up
  - name: restart-the-broker
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: remove
      arguments:
        area: queue
        name: broker
        fail_after: "true"

rollbacks[1]:
  - name: restore-the-broker
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: move-file
      arguments:
        area: queue
        from: broker-backup
        to: broker
"""


# Two plans that the operator allowed when they were asked for, and allows no
# more when the daemon starts them. The host does not exist.
CHECK_SHOP = """title: The shop answers while its cache is cold
kind: chaos
target:
  system: shop
  environment: staging

method[1]:
  - name: shop-health
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://shop.internal:8080/health"
"""
FILL_DISK = """title: The disk of the shop fills up
kind: chaos
target:
  system: shop
  environment: staging

method[1]:
  - name: fill-the-disk
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: fill
      arguments:
        area: disk
        name: ballast
        mebibytes: 1

rollbacks[1]:
  - name: free-the-disk
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: remove
      arguments:
        area: disk
        name: ballast
"""
# The entry of docker/policies/kronika.toon that lets a service run it.
FILL = "tumult-rehearsal/fill"


def tools(stack: Stack, *args: str) -> None:
    """One `tumult tools` command of the operator on the policy file."""
    done = subprocess.run(
        [stack.tumult, "tools", *args, "--policy", str(stack.policy)],
        env=stack.cli_env(),
        capture_output=True,
        text=True,
        check=False,
    )
    if done.returncode != 0:
        raise SystemExit(f"tumult tools {' '.join(args)}: {done.stderr}")


def register(stack: Stack, toon: str, values: dict | None = None) -> str:
    made = stack.admin.post("/api/runs/validate", {"toon": toon, "vars": values or {}})
    if not made.get("valid"):
        raise SystemExit(f"a definition of the pictures is not valid: {made}")
    return made["registry_id"]


def fence(text: str, start: str, language: str) -> str:
    """The first code block of `language` after `start` on a page."""
    after = text[text.index(start) :]
    return after.split(f"```{language}\n", 1)[1].split("```", 1)[0]


def admin_plugin(stack: Stack) -> None:
    """The plugin acme-spool of the docs page, as that page has it, allowed
    by the operator."""
    page = PLUGIN_PAGE.read_text(encoding="utf-8")
    folder = stack.work / "plugins/acme-spool"
    for name, start, language in (
        ("plugin.toon", "`plugin.toon`:", "toon"),
        ("actions/write-marker.sh", "`actions/write-marker.sh`:", "sh"),
        ("probes/spool-count.sh", "`probes/spool-count.sh`:", "sh"),
    ):
        path = folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(fence(page, start, language), encoding="utf-8")
        path.chmod(0o644 if language == "toon" else 0o755)
    for path in (folder.parent, folder, folder / "actions", folder / "probes"):
        path.chmod(0o755)
    tools(stack, "allow-plugin", str(folder), "--reason", "acme mailer spool checks")
    log("allowed the plugin acme-spool")


def slo_run(stack: Stack) -> None:
    """The run of the lesson From SLO to DORA, which names an SLO that the
    daemon keeps, so the daemon runs it."""
    toon = (DEMO_EXPERIMENTS / "api-worker-jobs-slo.toon").read_text(encoding="utf-8")
    run = request_run(stack.admin, register(stack, toon), "demo", {})
    approve(second_admin(stack), run, "a small fault, with budget left")
    wait_state(stack, run, "passed")
    log("a run named the SLO api-worker-jobs-availability")


def peer_calls(stack: Stack) -> None:
    for peer in PEERS:
        spans = subprocess.run(
            [sys.executable, str(OTLP), "--service", "api-worker", "--kind", "client"]
            + ["--name", "call", "--attr", f"peer.service={peer}"]
            + ["--resource", "deployment.environment.name=demo"],
            capture_output=True,
            check=True,
        ).stdout
        request = urllib.request.Request(
            stack.url + "/v1/traces",
            data=spans,
            method="POST",
            headers={
                "content-type": "application/x-protobuf",
                "Authorization": f"Bearer {stack.ingest_token}",
            },
        )
        with urllib.request.urlopen(request, timeout=30):
            pass
    log(f"api-worker called {', '.join(PEERS)}")


def new_version(stack: Stack) -> None:
    """A new version of the shop, which serves a critical function of a firm
    under the full framework, so it asks for a re-test."""
    subprocess.run(
        [stack.tumult, "change", "record", "--service", "shop", "--env", "lab"]
        + ["--service-version", "1.5.0", "--previous-version", "1.0.0"]
        + ["--source", "deploy"],
        env=stack.cli_env(),
        check=True,
        capture_output=True,
    )
    log("recorded the shop 1.5.0")


def container_run(stack: Stack) -> str:
    """The run of the Tour that pauses demo-postgres. It waits for an
    approval that no one gives. Its page reads the plan again, so the policy
    keeps its targets; stack.py gives no step of this daemon a Docker."""
    tools(stack, "allow-target", "demo-postgres")
    tools(stack, "allow-host", "demo-app:8080")
    toon = (ROOT / "demo/experiments/demo-container.toon").read_text(encoding="utf-8")
    return request_run(stack.admin, register(stack, toon), "demo", {})


def failed_rollback(stack: Stack) -> str:
    run_id = request_run(as_user(stack, "erin"), register(stack, STUCK), "demo", {})
    approve(stack.admin, run_id, "the queue is a stand-in")
    wait_state(stack, run_id, "rollback_pending")
    return run_id


def set_policy(stack: Stack, text: str) -> None:
    """Another tool policy, as one change that the daemon sees whole."""
    fresh = stack.policy.with_suffix(".new")
    fresh.write_text(text, encoding="utf-8")
    fresh.chmod(0o644)
    fresh.replace(stack.policy)


def refused_runs(stack: Stack, registry_id: str) -> tuple[str, str]:
    """A run that the daemon refuses for its host, and one for its function,
    before the first step. Both are approved while the tool policy allows
    them, and wait behind two runs that hold the two workers of the daemon.
    By the time a worker takes them, the operator took the entries away."""
    before = stack.policy.read_text(encoding="utf-8")
    second = second_admin(stack)
    for _ in range(2):
        # Allowed in demo, so it starts without an approval.
        request_run(stack.admin, registry_id, "demo", {"hold_s": "30"})
    tools(stack, "allow-host", "shop.internal:8080")
    runs = []
    for toon in (CHECK_SHOP, FILL_DISK):
        run = request_run(stack.admin, register(stack, toon), "staging", {})
        approve(second, run, "reviewed the plan with its team")
        runs.append(run)
    listed = re.search(r"^service_functions\[(\d+)\]: (.*)$", before, re.M)
    left = [name for name in re.split(r",\s*", listed[2]) if name != FILL]
    line = f"service_functions[{len(left)}]: {', '.join(left)}"
    set_policy(stack, before.replace(listed[0], line))
    for run in runs:
        wait_state(stack, run, "failed")
    set_policy(stack, before)
    log("two runs were refused before their first step")
    return runs[0], runs[1]


def starter(stack: Stack) -> dict:
    """The file that `tumult init` writes, registered, and a run of it in dev
    that admin asked for and approved."""
    folder = stack.work / "starter"
    folder.mkdir(exist_ok=True)
    subprocess.run([stack.tumult, "init"], cwd=folder, env=stack.cli_env(), check=True)
    toon = (folder / "experiment.toon").read_text(encoding="utf-8")
    registered = stack.admin.post("/api/runs/validate", {"toon": toon})
    if not registered.get("valid"):
        raise SystemExit(f"the first experiment is not valid: {registered}")
    run_id = request_run(stack.admin, registered["registry_id"], "dev", {})
    approve(stack.admin, run_id, "it moves a file of its own")
    wait_state(stack, run_id, "passed")
    return {
        "starter.toon": toon,
        "registry.starter": registered["registry_id"],
        "run.starter": run_id,
    }


def spike(stack: Stack) -> str:
    """A robustness run: a spike of users on the checkout service, which gets
    slower and comes back. It says nothing of a build, so no verdict of the
    page Performance reads it."""
    port = stack.target_port
    with (stack.work / "spike-service.log").open("w") as service_log:
        service = subprocess.Popen(
            [sys.executable, str(PROOF / "target.py"), str(port), "20"],
            stdout=service_log,
            stderr=subprocess.STDOUT,
        )
    try:
        wait_ready(port)
        journal = stack.work / "checkout-spike.journal.toon"
        toon = EXPERIMENTS / "checkout-spike.toon"
        stack.run(toon, journal, "--var", f"port={port}")
    finally:
        service.terminate()
        service.wait(timeout=10)
    return newest_experiment(stack, "checkout under a spike")


def group_late(stack: Stack) -> dict:
    slo_run(stack)
    peer_calls(stack)
    new_version(stack)
    known = json.loads((stack.work / "ids.json").read_text(encoding="utf-8"))
    host, function = refused_runs(stack, known["registry.governed"])
    admin_plugin(stack)
    return {
        "run.refused.host": host,
        "run.refused.function": function,
        "run.container": container_run(stack),
        "run.rollback": failed_rollback(stack),
        "experiment.spike": spike(stack),
        **starter(stack),
    }


# --- The group signals ------------------------------------------------------

# An alert with the name that leads to the same test as the open incident of the
# stand-in for PagerDuty, and one that leads to no test.
OPEN_ALERT = ("PostgresqlDown", "demo-postgres", "demo-postgres does not answer")
NO_TEST_ALERT = ("HighErrorRate", "demo-app", "One of ten answers is an error")
NOTICED_ALERT = ("JobsNotReady", "api-worker", "api-worker takes no job")
NOTICED_RUN = "api-worker jobs SLO"
SECOND_NS = 10**9
STAND_INS = ("pagerduty-stand-in", "incident-io-stand-in")


def in_words(at_ns: int) -> str:
    """A time as Alertmanager writes it."""
    whole = time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(at_ns // SECOND_NS))
    return f"{whole}.{at_ns % SECOND_NS // 10**6:03d}Z"


def alert(what: tuple[str, str, str], start_ns: int, end_ns: int = 0) -> dict:
    """One alert as Alertmanager sends it. With no end it is open."""
    name, service, summary = what
    return {
        "status": "resolved" if end_ns else "firing",
        "labels": {"alertname": name, "service": service, "severity": "critical"},
        "annotations": {"summary": summary},
        "startsAt": in_words(start_ns),
        "endsAt": in_words(end_ns) if end_ns else "0001-01-01T00:00:00Z",
        "generatorURL": "",
        "fingerprint": name.encode().hex()[:16],
    }


def send_alerts(stack: Stack, alerts: list[dict]) -> None:
    """One message of Alertmanager, with a token that is for alerts."""
    made = stack.admin.post(
        "/api/tokens",
        {"name": "alertmanager", "kind": "alerts", "environment": "demo"},
    )
    Api(stack.url, made["token"]).post(
        "/api/alerts/alertmanager",
        {
            "version": "4",
            "groupKey": "docs",
            "truncatedAlerts": 0,
            "status": "firing",
            "receiver": "tumult",
            "groupLabels": {},
            "commonLabels": {},
            "commonAnnotations": {},
            "externalURL": "",
            "alerts": alerts,
        },
    )


def until(what: str, look) -> object:
    """What `look` finds, once it is there."""
    for _ in range(150):
        found = look()
        if found:
            return found
        time.sleep(1)
    raise SystemExit(f"{what} did not come")


def group_signals(stack: Stack) -> dict:
    """Alerts of a sender, and the incidents of the stand-ins that stack.py
    connected this daemon to."""
    now = time.time_ns()
    noticed = newest_run(stack, NOTICED_RUN)
    fault = noticed["started_ns"] + 3 * SECOND_NS
    send_alerts(
        stack,
        [
            alert(OPEN_ALERT, now - 2 * MINUTE_NS),
            alert(NO_TEST_ALERT, now - 200 * MINUTE_NS, now - 190 * MINUTE_NS),
            alert(NOTICED_ALERT, fault, fault + 20 * SECOND_NS),
        ],
    )
    until(
        "the alert during a run",
        lambda: [
            row for row in stack.admin.get("/api/alerts")["alerts"] if row.get("run")
        ],
    )
    incidents = until(
        "the incidents of the two stand-ins",
        lambda: (
            rows
            if len(rows := stack.admin.get("/api/incidents")["from_tools"]) >= 3
            else None
        ),
    )
    opened = next(row for row in incidents if row["state"] == "open")
    log(f"three alerts, and {len(incidents)} incidents of {' and '.join(STAND_INS)}")
    return {
        "experiment.noticed": noticed["id"],
        "incident.open.tool": opened["lei"],
        "incident.open": opened["reference"],
    }
