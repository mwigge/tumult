#!/usr/bin/env python3
"""The checks of scripts/proof/demo-up/proof.sh, one phase at a time, on a
clean copy of the checkout where `make demo` started the compose project
tumult-demo.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. No line prints a secret. A phase hands what the next one needs to
the state file: the id of a run and a hash of the token of tumult-mcp, never
the value.

    python3 scripts/proof/demo-up/check.py PHASE --clone DIR --log FILE --state FILE

The phases, in the order proof.sh runs them:
  first    after `make demo`: .env, the printed addresses, the token of
           tumult-mcp, and a run that lands in Krönika with it
  stopped  after `make demo-stop`: no container left, the data kept
  kept     after `make demo` again: the run and the token are still there
  reset    after `make demo-reset`: the run is gone, the password is the
           same, and tumult-mcp has a new token that a new run lands with
"""

import argparse
import hashlib
import json
import os
import re
import stat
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

KRONIKA = ports.url("KRONIKA_HOST_HTTP_PORT", "")
# What each address that make demo prints must answer. The MCP server asks
# for its token, so any answer of HTTP shows it is up.
ADDRESSES = {
    14318: "page",
    8088: "page",
    3301: "page",
    8080: "ok",
    3100: "any",
}
# A demo experiment that needs no outside service: a fake adapter.
EXPERIMENT = "/demo/experiments/demo-agentic.toon"
VIA_DAEMON = "via daemon (http://tumultd:4318)"
# The people of the demo. Each signs in with DEMO_PASSWORD of .env.
PEOPLE = ("admin", "learner", "reviewer", "second-admin", "bob")
# Volumes that hold the data of Krönika and of SigNoz.
DATA_VOLUMES = ("tumult-demo_tumult-kronika-data", "tumult-demo_signoz-telemetry")
SECRETS = (
    "KRONIKA_BOOTSTRAP_TOKEN",
    "KRONIKA_INGEST_TOKEN",
    "TUMULT_MCP_DAEMON_TOKEN",
)


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def fetch(request):
    """The status and the body of a request, 0 when nothing answered."""
    try:
        with urllib.request.urlopen(request, timeout=10) as answer:
            return answer.status, answer.read().decode(errors="replace")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode(errors="replace")
    except OSError as error:
        return 0, str(error)


class Clone:
    """The copy of the checkout, its stack, and the checks that ran."""

    def __init__(self, path, log, state):
        self.path = Path(path)
        self.env_file = self.path / ".env"
        self.log = Path(log).read_text() if log else ""
        self.state_file = Path(state)
        self.compose = [
            "docker",
            "compose",
            "--env-file",
            str(self.env_file),
            "-p",
            PROJECT,
            "-f",
            str(self.path / "docker/docker-compose.demo.yml"),
            "-f",
            str(self.path / "docker/docker-compose.kronika.yml"),
            "-f",
            str(self.path / "docker/docker-compose.labs.yml"),
        ]
        self.failed = 0

    def line(self, ok, text):
        print(("ok   " if ok else "FAIL ") + text, flush=True)
        if not ok:
            self.failed += 1
        return ok

    def run(self, *args, timeout=600):
        return subprocess.run(
            self.compose + list(args),
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
            cwd=self.path,
        )

    def value(self, key):
        found = re.findall(rf"^{key}=(.*)$", self.env_file.read_text(), re.M)
        return found[-1] if found else None

    def api(self, path, token=None):
        """The status and the body of a request to Krönika on the host."""
        request = urllib.request.Request(KRONIKA + path)
        token = token or self.value("KRONIKA_BOOTSTRAP_TOKEN")
        request.add_header("Authorization", f"Bearer {token}")
        return fetch(request)

    def state(self):
        if not self.state_file.exists():
            return {}
        return json.loads(self.state_file.read_text())

    def save(self, **values):
        self.state_file.write_text(json.dumps({**self.state(), **values}))


def check_env_file(clone):
    mode = stat.S_IMODE(os.stat(clone.env_file).st_mode)
    clone.line(mode == 0o600, f".env is for its owner only (mode {oct(mode)})")
    for key in SECRETS:
        clone.line(bool(clone.value(key)), f".env holds {key}")
    clone.line(clone.value("SIGNOZ") == "1", ".env keeps SIGNOZ=1")
    clone.line(
        clone.value("COMPOSE_PROFILES") is not None, ".env keeps COMPOSE_PROFILES"
    )


def check_addresses(clone):
    """Each address the hints of make demo print answers, and the hints say
    how to sign in."""
    hints = clone.log.split("The Tumult demo is up", 1)[-1]
    printed = re.findall(r"http://localhost:(\d+)(/\S*)", hints)
    ports = {int(port) for port, _ in printed}
    clone.line(
        ports == set(ADDRESSES), f"make demo printed the addresses {sorted(ports)}"
    )
    for port, path in dict.fromkeys(printed):
        status, body = fetch(urllib.request.Request(f"http://127.0.0.1:{port}{path}"))
        want = ADDRESSES.get(int(port), "page")
        if want == "page":
            ok = status == 200 and "<html" in body.lower()
        elif want == "ok":
            ok = status == 200
        else:
            ok = 0 < status < 500
        clone.line(ok, f"http://localhost:{port}{path} answers (HTTP {status})")
    clone.line(
        "  User:      admin\n  Password:  admin\n" in hints,
        "the hints say to sign in as admin with the password admin",
    )
    clone.line(
        "  User:      admin@tumult.local\n  Password:  Tumult-local-1\n" in hints,
        "the hints say how to sign in to SigNoz",
    )


def signs_in(name):
    """The answer to a sign-in of `name` with the password of a new demo."""
    request = urllib.request.Request(
        KRONIKA + "/api/auth/login",
        data=json.dumps({"username": name, "password": "admin"}).encode(),
        headers={"content-type": "application/json"},
    )
    status, body = fetch(request)
    return json.loads(body) if status == 200 else None


def check_people(clone):
    """Every person signs in with the one password, and changes nothing. bob
    comes with the seed, which takes about a minute."""
    clone.line(clone.value("DEMO_PASSWORD") == "admin", ".env has the password admin")
    for name in PEOPLE:
        answer = wait_for(lambda name=name: signs_in(name)) or {}
        clone.line(
            answer.get("must_change") is False,
            f"{name} signs in with admin and is not asked for a new password",
        )


def check_mcp_token(clone):
    """The token of tumult-mcp is an operator token of demo-mcp, not the
    bootstrap token, and tumult-mcp runs with it."""
    token = clone.value("TUMULT_MCP_DAEMON_TOKEN") or ""
    clone.line(
        token != clone.value("KRONIKA_BOOTSTRAP_TOKEN"),
        "TUMULT_MCP_DAEMON_TOKEN is not the bootstrap token",
    )
    status, body = clone.api("/api/me", token=token)
    me = json.loads(body) if status == 200 else {}
    clone.line(
        me.get("authenticated") is True
        and me.get("username") == "demo-mcp"
        and me.get("role") == "operator"
        and me.get("env_scopes") == [],
        "Krönika knows the token of tumult-mcp as demo-mcp, an operator with no scope",
    )
    shown = subprocess.run(
        ["docker", "inspect", "-f", "{{range .Config.Env}}{{println .}}{{end}}"]
        + ["demo-mcp"],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    ).stdout
    clone.line(
        "TUMULT_DAEMON_URL=" in shown and "TUMULT_MCP_TOKEN=" not in shown,
        "tumult-mcp asks Krönika who a token names, and has no shared token",
    )
    clone.line(
        f"TUMULT_DAEMON_TOKEN={token}\n" in shown,
        "tumult-mcp runs with the token of .env",
    )


def last_use(clone):
    """When Krönika last saw the newest live token of demo-mcp, in ns."""
    status, body = clone.api("/api/tokens")
    if status != 200:
        return None
    mine = [
        token
        for token in json.loads(body)["tokens"]
        if token.get("username") == "demo-mcp" and not token.get("revoked")
    ]
    if not mine:
        return None
    newest = max(mine, key=lambda token: token["created_at_ns"])
    return newest.get("last_used_at_ns") or 0


def run_in_mcp(clone, name):
    """Run the demo experiment, which needs no Docker, with the CLI in
    tumult-mcp, as demo-check runs the demo GameDay there: its exit status,
    its output and the id of its run."""
    journal = f"/journals/proof-{name}.journal.toon"
    ran = clone.run(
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
    text = clone.run("exec", "-T", "tumult-mcp", "cat", journal).stdout
    found = re.search(r'^experiment_id: "?([^"\n]+)"?$', text, re.M)
    return ran.returncode, ran.stdout + ran.stderr, found[1] if found else None


def wait_for(probe, wait=30):
    deadline = time.monotonic() + wait
    while True:
        if probe() or time.monotonic() >= deadline:
            return probe()
        time.sleep(2)


def check_run_lands(clone, name):
    """A run in tumult-mcp lands in Krönika, sent with the token of
    tumult-mcp: the last use of that token moves. Returns the run id."""
    before = last_use(clone)
    clone.line(before is not None, "Krönika lists the token of demo-mcp")
    status, output, run_id = run_in_mcp(clone, name)
    sent = status == 0 and VIA_DAEMON in output and run_id is not None
    if not clone.line(
        sent, f"a run in tumult-mcp sent its journal to tumultd ({name})"
    ):
        print(output[-2000:])
        return None
    landed = wait_for(lambda: clone.api(f"/api/experiments/{run_id}")[0] == 200)
    clone.line(landed, f"Krönika holds the run {run_id}")
    used = wait_for(lambda: (last_use(clone) or 0) > (before or 0))
    clone.line(used, "the run used the token of tumult-mcp, not the bootstrap token")
    return run_id


def first(clone):
    check_env_file(clone)
    check_addresses(clone)
    check_people(clone)
    check_mcp_token(clone)
    run_id = check_run_lands(clone, "first")
    clone.save(
        run_id=run_id,
        token=digest(clone.value("TUMULT_MCP_DAEMON_TOKEN") or ""),
    )


def of_project(*command):
    """What a docker listing command prints for the project, one per line."""
    command = [*command, "--filter", f"label=com.docker.compose.project={PROJECT}"]
    listed = subprocess.run(
        command, capture_output=True, text=True, timeout=30, check=False
    )
    return listed.stdout.split()


def stopped(clone):
    left = of_project("docker", "ps", "-aq")
    clone.line(not left, f"make demo-stop left no container ({len(left)} left)")
    volumes = set(of_project("docker", "volume", "ls", "-q"))
    for name in DATA_VOLUMES:
        clone.line(name in volumes, f"make demo-stop kept the volume {name}")


def kept(clone):
    state = clone.state()
    run_id = state.get("run_id")
    status, _ = clone.api(f"/api/experiments/{run_id}")
    clone.line(status == 200, f"Krönika still holds the run {run_id} (HTTP {status})")
    token = clone.value("TUMULT_MCP_DAEMON_TOKEN") or ""
    clone.line(digest(token) == state.get("token"), ".env kept the token of tumult-mcp")
    clone.line(
        "Made an operator token" not in clone.log,
        "make demo made no new token for tumult-mcp",
    )
    check_mcp_token(clone)
    check_run_lands(clone, "kept")


def reset(clone):
    state = clone.state()
    run_id = state.get("run_id")
    status, _ = clone.api(f"/api/experiments/{run_id}")
    clone.line(
        status == 404, f"Krönika no longer holds the run {run_id} (HTTP {status})"
    )
    token = clone.value("TUMULT_MCP_DAEMON_TOKEN") or ""
    clone.line(digest(token) != state.get("token"), "tumult-mcp has a new token")
    clone.line(
        "Made an operator token" in clone.log,
        "make demo-reset made the new token",
    )
    check_addresses(clone)
    check_people(clone)
    check_mcp_token(clone)
    check_run_lands(clone, "reset")


PHASES = {"first": first, "stopped": stopped, "kept": kept, "reset": reset}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n", 1)[0])
    parser.add_argument("phase", choices=sorted(PHASES))
    parser.add_argument("--clone", required=True)
    parser.add_argument("--log", default="")
    parser.add_argument("--state", required=True)
    args = parser.parse_args()
    clone = Clone(args.clone, args.log, args.state)
    PHASES[args.phase](clone)
    return 1 if clone.failed else 0


if __name__ == "__main__":
    sys.exit(main())
