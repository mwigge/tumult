#!/usr/bin/env python3
"""The checks of scripts/proof/one-stack/proof.sh against the running compose
project tumult-demo: the demo, SigNoz and Krönika as one stack.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the throwaway values of the stack from --env-file, and
writes TUMULT_MCP_DAEMON_TOKEN there when it starts tumult-mcp again. Its
last phase starts the stack again from nothing with SIGNOZ=0.

    python3 scripts/proof/one-stack/check.py --env-file PATH
"""

import argparse
import json
import os
import re
import secrets
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
PROJECT = "tumult-demo"
# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

KRONIKA = ports.url("KRONIKA_HOST_HTTP_PORT", "")
SIGNOZ_UI = ports.url("SIGNOZ_PORT")
COLLECTOR_METRICS = ports.url("COLLECTOR_METRICS_PORT", "/metrics")
# The services of the stack without a profile, by what each must show.
HEALTHY = {
    "demo-postgres",
    "demo-postgres-standby",
    "demo-app",
    "demo-sshd",
    "signoz",
    "signoz-clickhouse",
    "signoz-ingester",
    "tumult-mcp",
    "tumultd",
    "docker-proxy",
    "labs",
    "chaos-target",
    "shop",
}
RUNNING = {"tumult-collector", "demo-traffic"}
ONE_SHOT = {"seed", "report", "chaos-setup", "tumult-mcp-volumes"}
# The host ports of the stack, each on 127.0.0.1 only.
PORTS = {
    "demo-postgres": {5433},
    "demo-app": {8080},
    "demo-sshd": {2222},
    "signoz": {3301},
    "tumult-mcp": {3100},
    "labs": {8088},
    "tumult-collector": {18888},
    "tumultd": {14317, 14318},
}
# The exporters of the collector that reach SigNoz (docker/tumult-collector).
SIGNOZ_EXPORTERS = ("otlp_grpc/signoz", "clickhouse")
# The services that SIGNOZ=0 leaves out.
SIGNOZ_SERVICES = ("signoz", "signoz-clickhouse", "signoz-ingester")
# A demo experiment that needs no outside service: a fake adapter.
EXPERIMENT = "/demo/experiments/demo-agentic.toon"
VIA_DAEMON = "via daemon (http://tumultd:4318)"


class Stack:
    """The compose project of the proof, and the checks that ran on it."""

    def __init__(self, env_file):
        self.env_file = Path(env_file)
        self.compose = [
            "docker",
            "compose",
            "--env-file",
            str(self.env_file),
            "-p",
            PROJECT,
            "-f",
            str(REPO / "docker/docker-compose.demo.yml"),
            "-f",
            str(REPO / "docker/docker-compose.kronika.yml"),
            "-f",
            str(REPO / "docker/docker-compose.labs.yml"),
        ]
        self.failed = 0

    def line(self, ok, text):
        print(("ok   " if ok else "FAIL ") + text, flush=True)
        if not ok:
            self.failed += 1
        return ok

    def run(self, *args, stdin=None, timeout=600, env=None):
        return subprocess.run(
            self.compose + list(args),
            input=stdin,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
            env={**os.environ, **(env or {})},
        )

    def value(self, key):
        found = re.findall(rf"^{key}=(.*)$", self.env_file.read_text(), re.M)
        return found[-1] if found else ""

    def set_value(self, key, value):
        text = self.env_file.read_text()
        self.env_file.write_text(re.sub(rf"(?m)^{key}=.*$", f"{key}={value}", text))

    def services(self):
        """Each container of the project by service: its row of `ps`."""
        out = self.run("ps", "-a", "--format", "json").stdout.strip()
        if out.startswith("["):
            rows = json.loads(out)
        else:
            rows = [json.loads(line) for line in out.splitlines() if line.strip()]
        return {row["Service"]: row for row in rows}

    def api(self, path, token=None, body=None):
        """The status and the body of a request to Krönika on the host."""
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(KRONIKA + path, data=data)
        token = token or self.value("KRONIKA_BOOTSTRAP_TOKEN")
        request.add_header("Authorization", f"Bearer {token}")
        if data is not None:
            request.add_header("Content-Type", "application/json")
        return fetch(request)


def fetch(request):
    """The status and the body of a request, 0 when nothing answered."""
    try:
        with urllib.request.urlopen(request, timeout=10) as answer:
            return answer.status, answer.read().decode(errors="replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode(errors="replace")
    except OSError as error:
        return 0, str(error)


def state_of(row):
    """What a row of `ps` says, in the words the checks use."""
    if row["State"] == "exited":
        return f"exited {row.get('ExitCode')}"
    return row.get("Health") or row["State"]


def settled(rows, without=()):
    """The services that are not yet as they must be, with their state."""
    wanted = {name: "healthy" for name in HEALTHY}
    wanted.update({name: "running" for name in RUNNING})
    wanted.update({name: "exited 0" for name in ONE_SHOT})
    return {
        name: state_of(rows[name]) if name in rows else "missing"
        for name, want in wanted.items()
        if name not in without
        and (name not in rows or not fits(state_of(rows[name]), want))
    }


def fits(state, want):
    """A service that must run may also report healthy through its check."""
    return state == want or (want == "running" and state == "healthy")


def check_services(stack, wait, without=(), label=""):
    deadline = time.monotonic() + wait
    pending = settled(stack.services(), without)
    while pending and time.monotonic() < deadline:
        if any(state.startswith("exited") for state in pending.values()):
            break
        time.sleep(5)
        pending = settled(stack.services(), without)
    stack.line(
        not pending,
        f"{label}every service is healthy, running or done with 0"
        + (f"; not yet: {pending}" if pending else ""),
    )


def check_ports(stack):
    rows = stack.services()
    published = {}
    loopback = True
    for name, row in rows.items():
        for publisher in row.get("Publishers") or []:
            if not publisher.get("PublishedPort"):
                continue
            published.setdefault(name, set()).add(publisher["PublishedPort"])
            loopback = loopback and publisher.get("URL") == "127.0.0.1"
    stack.line(loopback, "every published port of the project is on 127.0.0.1")
    stack.line(published == PORTS, f"the published ports are {sorted_ports(published)}")


def sorted_ports(published):
    return {name: sorted(ports) for name, ports in sorted(published.items())}


def check_kronika(stack):
    status, _ = stack.api("/healthz")
    stack.line(status == 200, f"Krönika answers on {KRONIKA}/healthz (HTTP {status})")
    status, page = stack.api("/")
    stack.line(
        status == 200 and "<html" in page.lower(),
        f"the web UI answers on {KRONIKA}/ (HTTP {status})",
    )


def run_in_mcp(stack, name):
    """Run the demo experiment, which needs no Docker, with the CLI in
    tumult-mcp, as demo-check runs the demo GameDay there: its exit status,
    its output and the id of its run."""
    journal = f"/journals/proof-{name}.journal.toon"
    ran = stack.run(
        "exec",
        "-T",
        "tumult-mcp",
        "tumult",
        "run",
        EXPERIMENT,
        "--journal-path",
        journal,
        "--force",
    )
    output = ran.stdout + ran.stderr
    text = stack.run("exec", "-T", "tumult-mcp", "cat", journal).stdout
    found = re.search(r'^experiment_id: "?([^"\n]+)"?$', text, re.M)
    return ran.returncode, output, found[1] if found else None


def in_kronika(stack, run_id, wait=30):
    deadline = time.monotonic() + wait
    while True:
        status, _ = stack.api(f"/api/experiments/{run_id}")
        if status == 200 or time.monotonic() >= deadline:
            return status == 200
        time.sleep(2)


def check_run_lands(stack, name, how):
    status, output, run_id = run_in_mcp(stack, name)
    stack.line(
        status == 0 and VIA_DAEMON in output and run_id is not None,
        f"a demo run in tumult-mcp sent its journal to tumultd ({how})",
    )
    if run_id is None:
        print(output[-2000:])
        return
    stack.line(in_kronika(stack, run_id), f"Krönika holds the run {run_id} ({how})")


def restart_mcp(stack, token, wait=180):
    """Write the token of tumult-mcp to the env file and start it again."""
    stack.set_value("TUMULT_MCP_DAEMON_TOKEN", token)
    stack.run("up", "-d", "--no-deps", "tumult-mcp")
    deadline = time.monotonic() + wait
    while time.monotonic() < deadline:
        row = stack.services().get("tumult-mcp")
        if row and state_of(row) == "healthy":
            return True
        time.sleep(3)
    return False


def refused_run(stack, name, how):
    status, output, _ = run_in_mcp(stack, name)
    refused = "daemon rejected journal import: HTTP 401" in output
    stack.line(status != 0 and refused, f"tumultd refuses the journal of a run {how}")


def check_no_token_is_no_admin(stack):
    """An empty TUMULT_MCP_DAEMON_TOKEN: no token of admin stands in."""
    shown = stack.run(
        "exec", "-T", "tumult-mcp", "sh", "-c", 'echo "token=[$TUMULT_DAEMON_TOKEN]"'
    ).stdout.strip()
    stack.line(shown == "token=[]", "tumult-mcp holds no token of the daemon")
    refused_run(stack, "no-token", "with no token")


def check_a_wrong_token_is_refused(stack):
    started = restart_mcp(stack, f"kro_proof_wrong_{secrets.token_hex(16)}")
    stack.line(started, "tumult-mcp starts again with a wrong daemon token")
    refused_run(stack, "wrong-token", "with a wrong token")
    # The run's spans still reach Krönika through the collector, so the run
    # may show from telemetry; the check is that its journal was refused.


def operator_token(stack):
    """A token of a new operator user with no scope, as the seed makes one
    for bob: a new user must change the one-time password first, and the
    change revokes the token that made it."""
    first, second = secrets.token_hex(12), secrets.token_hex(12)
    body = {"username": "demo-mcp", "password": first, "role": "operator"}
    status, answer = stack.api("/api/users", body=body)
    if status != 201:
        return None, f"no user: HTTP {status} {answer}"
    user = json.loads(answer)["id"]
    status, answer = stack.api(
        "/api/tokens", body={"name": "demo-mcp", "user_id": user}
    )
    if status not in (200, 201):
        return None, f"no first token: HTTP {status} {answer}"
    change = {"current_password": first, "new_password": second}
    status, answer = stack.api(
        "/api/auth/change-password", token=json.loads(answer)["token"], body=change
    )
    if status != 200:
        return None, f"no password change: HTTP {status} {answer}"
    status, answer = stack.api(
        "/api/tokens", body={"name": "demo-mcp", "user_id": user}
    )
    if status not in (200, 201):
        return None, f"no token: HTTP {status} {answer}"
    return json.loads(answer)["token"], "made"


def check_the_operator_token(stack, name="operator", label=""):
    token, how = operator_token(stack)
    if not stack.line(token is not None, f"an operator token for tumult-mcp: {how}"):
        return
    started = restart_mcp(stack, token)
    stack.line(started, "tumult-mcp starts again with TUMULT_MCP_DAEMON_TOKEN")
    check_run_lands(stack, name, f"{label}TUMULT_MCP_DAEMON_TOKEN, an operator")


def span(trace_id):
    now = time.time_ns()
    attributes = [
        {"key": "service.name", "value": {"stringValue": "one-stack-proof"}},
        {"key": "deployment.environment.name", "value": {"stringValue": "demo"}},
    ]
    one = {
        "traceId": trace_id,
        "spanId": secrets.token_hex(8),
        "name": "one-stack-proof-span",
        "kind": 2,
        "startTimeUnixNano": str(now - 5_000_000),
        "endTimeUnixNano": str(now),
    }
    scope = {"scope": {"name": "one-stack-proof"}, "spans": [one]}
    return {
        "resourceSpans": [
            {"resource": {"attributes": attributes}, "scopeSpans": [scope]}
        ]
    }


def in_mcp(stack, *argv, stdin=None):
    """Run a command in tumult-mcp, inside the network of the stack."""
    return stack.run("exec", "-T", "tumult-mcp", *argv, stdin=stdin)


def send_trace(stack, wait=60):
    """Send one span to the collector over OTLP/HTTP from inside the network;
    the id of its trace, or None when the collector never took it."""
    trace_id = secrets.token_hex(16)
    body = json.dumps(span(trace_id))
    deadline = time.monotonic() + wait
    while True:
        sent = in_mcp(
            stack,
            "curl",
            "-sf",
            "-m",
            "10",
            "-X",
            "POST",
            "http://tumult-collector:4318/v1/traces",
            "-H",
            "content-type: application/json",
            "--data-binary",
            "@-",
            stdin=body,
        )
        if sent.returncode == 0:
            return trace_id
        if time.monotonic() >= deadline:
            return None
        time.sleep(3)


def trace_in_tumultd(stack, trace_id, wait=90):
    deadline = time.monotonic() + wait
    while True:
        status, body = stack.api(f"/api/traces/{trace_id}")
        if status == 200 and "one-stack-proof-span" in body:
            return True
        if time.monotonic() >= deadline:
            return False
        time.sleep(3)


def check_the_collector_forwards_a_trace(stack, label=""):
    trace_id = send_trace(stack)
    stack.line(
        trace_id is not None, f"{label}the collector takes a span over OTLP/HTTP"
    )
    if trace_id is None:
        return None
    found = trace_in_tumultd(stack, trace_id)
    stack.line(
        found, f"{label}tumultd holds the trace {trace_id} the collector forwarded"
    )
    return trace_id


def inspect(field, container):
    ran = subprocess.run(
        ["docker", "inspect", "-f", field, container],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    return ran.stdout.strip() if ran.returncode == 0 else None


def check_the_collector(stack, signoz_file, label=""):
    args = json.loads(inspect("{{json .Args}}", "demo-collector") or "[]")
    files = [
        f"--config=/etc/otelcol-contrib/{name}"
        for name in ("tumultd.yaml", signoz_file)
    ]
    stack.line(
        all(item in args for item in files),
        f"{label}the collector runs with tumultd.yaml and {signoz_file}",
    )
    restarts = inspect("{{.RestartCount}}", "demo-collector")
    running = inspect("{{.State.Status}}", "demo-collector")
    stack.line(
        restarts == "0" and running == "running",
        f"{label}the collector runs and never restarted (restarts {restarts})",
    )


def exporter_spans():
    """The spans each exporter of the collector sent and failed to send, from
    its self-telemetry: {(kind, exporter): count}."""
    status, text = fetch(urllib.request.Request(COLLECTOR_METRICS))
    counts = {}
    if status != 200:
        return counts
    pattern = re.compile(
        r"^otelcol_exporter_(sent|send_failed)_spans(?:_total)?\{([^}]*)\} (\S+)$"
    )
    for line in text.splitlines():
        found = pattern.match(line)
        exporter = found and re.search(r'exporter="([^"]+)"', found[2])
        if not exporter:
            continue
        key = (found[1], exporter[1])
        counts[key] = counts.get(key, 0) + float(found[3])
    return counts


def in_signoz_store(stack, trace_id, wait=120):
    """Whether the ClickHouse of SigNoz holds the trace: the table the
    clickhouse exporter of config.yaml writes."""
    query = (
        f"SELECT count() FROM signoz_traces.otel_traces WHERE TraceId = '{trace_id}'"
    )
    deadline = time.monotonic() + wait
    while True:
        asked = in_mcp(
            stack,
            "curl",
            "-sf",
            "-m",
            "10",
            "http://signoz-clickhouse:8123/",
            "--data-binary",
            "@-",
            stdin=query,
        )
        if asked.returncode == 0 and asked.stdout.strip() not in ("", "0"):
            return True
        if time.monotonic() >= deadline:
            return False
        time.sleep(5)


def check_signoz_takes_the_trace(stack, trace_id):
    status, _ = fetch(urllib.request.Request(SIGNOZ_UI))
    stack.line(status == 200, f"the SigNoz UI answers on {SIGNOZ_UI} (HTTP {status})")
    check_the_collector(stack, "signoz-1.yaml")
    counts = exporter_spans()
    for exporter in SIGNOZ_EXPORTERS:
        sent = counts.get(("sent", exporter), 0)
        failed = counts.get(("send_failed", exporter), 0)
        stack.line(
            sent > 0 and failed == 0,
            f"the collector sent {sent:.0f} spans to SigNoz through {exporter}, "
            f"{failed:.0f} failed",
        )
    if trace_id is None:
        stack.line(False, "SigNoz holds the trace: no trace was sent")
        return
    stack.line(
        in_signoz_store(stack, trace_id),
        f"the store of SigNoz holds the trace {trace_id}",
    )


def check_without_signoz(stack, wait):
    """SIGNOZ=0: the stack again from nothing, as `SIGNOZ=0 make demo` starts
    it, without SigNoz. The token of the last phase was in the store that
    goes, so the run at the end gets a new one."""
    label = "SIGNOZ=0: "
    stack.set_value("TUMULT_MCP_DAEMON_TOKEN", "")
    stack.run("--profile", "forecast", "down", "-v", "--remove-orphans")
    left_out = [word for name in SIGNOZ_SERVICES for word in ("--scale", f"{name}=0")]
    up = stack.run("up", "-d", *left_out, env={"SIGNOZ": "0"}, timeout=1800)
    tail = (up.stdout + up.stderr).strip().splitlines()[-3:]
    stack.line(
        up.returncode == 0,
        f"{label}the stack starts from nothing without the services of SigNoz"
        + ("" if up.returncode == 0 else f": {tail}"),
    )
    check_services(stack, wait, without=set(SIGNOZ_SERVICES), label=label)
    rows = stack.services()
    stack.line(
        not set(SIGNOZ_SERVICES) & set(rows)
        and all(
            inspect("{{.Name}}", f"demo-{name}") is None for name in SIGNOZ_SERVICES
        ),
        f"{label}no SigNoz container",
    )
    check_the_collector(stack, "signoz-0.yaml", label)
    check_the_collector_forwards_a_trace(stack, label)
    check_the_operator_token(stack, "without-signoz", label)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--env-file", required=True)
    parser.add_argument("--wait", type=float, default=900)
    args = parser.parse_args()
    stack = Stack(args.env_file)
    check_services(stack, args.wait)
    check_ports(stack)
    check_kronika(stack)
    check_no_token_is_no_admin(stack)
    trace_id = check_the_collector_forwards_a_trace(stack)
    check_signoz_takes_the_trace(stack, trace_id)
    check_a_wrong_token_is_refused(stack)
    check_the_operator_token(stack)
    check_without_signoz(stack, args.wait)
    if stack.failed:
        print(f"FAIL {stack.failed} check(s) failed")
        return 1
    print("ok   every check passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
