#!/usr/bin/env python3
"""Krönika with data of its own, for the docs pictures that need no Docker.

shoot.sh runs this with a work dir of its own in DOCS_SHOTS_WORK, with
tumultd and tumult in its folder bin. It starts that tumultd on two loopback
ports, with a lake, a tool policy, an org file and tokens of its
own. It seeds it with the seed of the demo (the service `seed` of
docker/docker-compose.kronika.yml), as that file has it, and takes the
groups of shots.json with the stack `docs`, in their order. The data step of
a group is the function of data.py with its name.

The group `stopped` comes last: its commands open the lake, so the daemon
is down by then.

Usage: stack.py pictures [name ...]
       stack.py cast <file>
"""

from __future__ import annotations

import importlib.util
import json
import os
import re
import secrets
import signal
import subprocess
import sys
import threading
import time
import urllib.request
from pathlib import Path

import cast
import data
import shots

ROOT = Path(__file__).resolve().parents[2]
WORK = Path(os.environ.get("DOCS_SHOTS_WORK", "docs-shots-work"))
COMPOSE = ROOT / "docker/docker-compose.kronika.yml"
DEMO = ROOT / "demo/kronika"
STOPPED = "stopped"
# The group whose daemon reads the stand-ins for two incident tools.
SIGNALS = "signals"
STAND_INS = ROOT / "docker/incident-stand-ins/server.py"
# What the peers of reconcile() belong to: a provider of the register of
# information that the pictures import, one peer of our own, and one peer
# (ledger-api) that nothing covers. See docs/guides/dora-register.md.
PROVIDERS = """
providers:
  - code: 549300CLOUDPROVIDR38
    peers: [card-gateway, "*.stripe.com"]
own_peers: [payments-db]
"""


def step(message: str) -> None:
    sys.stdout.write(f"== docs-shots: {message}\n")
    sys.stdout.flush()


def seed_script(compose: str) -> str:
    """The shell script of the service `seed`, with the `$$` of compose
    taken back to `$`."""
    lines = compose.splitlines()
    start = lines.index("  seed:")
    block = next(
        number for number in range(start, len(lines)) if lines[number].strip() == "- |"
    )
    indent = len(lines[block]) - len(lines[block].lstrip()) + 2
    script = []
    for line in lines[block + 1 :]:
        if line.strip() and len(line) - len(line.lstrip()) < indent:
            break
        script.append(line[indent:])
    return "\n".join(script).replace("$$", "$")


def on_this_host(script: str, url: str) -> str:
    """The seed with the paths of its container taken to this checkout."""
    places = (
        ("http://tumultd:4318", url),
        ("/tmp/journals", str(WORK / "journals")),
        ("@/topology.toml", f"@{DEMO}/topology.toml"),
        # Not the path /manual/experiments/ of the API.
        (" /experiments/", f" {DEMO}/experiments/"),
        ("sh /incidents/", f"sh {DEMO}/incidents/"),
        ("sh /gamedays/", f"sh {DEMO}/gamedays/"),
        ("sh /slos/", f"sh {DEMO}/slos/"),
    )
    for there, here in places:
        if there not in script:
            raise SystemExit(f"the seed of the demo no longer names {there}")
        script = script.replace(there, here)
    return script


def stand_ins() -> str:
    """Serve the incident stand-ins of the demo on a loopback port of this
    process, and give their address."""
    spec = importlib.util.spec_from_file_location("stand_ins", STAND_INS)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    server = module.StandIns(("127.0.0.1", 0))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    keys = {
        ("pagerduty-stand-in", "pagerduty"): module.PAGERDUTY_KEY,
        ("incident-io-stand-in", "incident_io"): module.INCIDENT_IO_KEY,
    }
    folder = WORK / "keys"
    folder.mkdir(mode=0o700, exist_ok=True)
    entries = []
    for (name, kind), key in keys.items():
        file = folder / name
        file.touch(mode=0o600)
        file.write_text(f"{key}\n", encoding="utf-8")
        entries.append(
            f"""[[connector]]
name = "{name}"
kind = "{kind}"
url = "http://127.0.0.1:{server.server_port}"
private_address = true
environment = "demo"
key_file = "{file}"
read = ["incidents"]
every_minutes = 1
"""
        )
    return "\n".join(entries)


class Daemon:
    """One tumultd of the work dir."""

    def __init__(self) -> None:
        self.grpc = f"127.0.0.1:{os.environ['DOCS_SHOTS_GRPC_PORT']}"
        self.http = f"127.0.0.1:{os.environ['DOCS_SHOTS_HTTP_PORT']}"
        self.process: subprocess.Popen | None = None
        self.lake = WORK / "lake.duckdb"
        self.policy = WORK / "tools.toon"
        self.connectors = WORK / "connectors.toml"
        # The password of every person of a new demo.
        self.password = "admin"
        self.token = f"kro_docs_seed_{secrets.token_hex(24)}"
        self.ingest = f"kro_docs_ingest_{secrets.token_hex(24)}"

    def files(self) -> None:
        """The org file, the tool policy and stack.json of the work dir."""
        org = (DEMO / "org.yaml").read_text(encoding="utf-8")
        (WORK / "org.yaml").write_text(org + PROVIDERS, encoding="utf-8")
        # This daemon runs on the host, next to a demo that may be up. A step
        # that asks for Docker gets a socket that is not there, so no run of
        # the pictures reaches a container.
        listed = (ROOT / "docker/policies/kronika.toon").read_text(encoding="utf-8")
        self.policy.write_text(listed + "step_env[1]: DOCKER_HOST\n", encoding="utf-8")
        self.policy.chmod(0o644)
        stack = {
            "url": f"http://{self.http}",
            "grpc": f"http://{self.grpc}",
            "lake": str(self.lake),
            "policy": str(self.policy),
            "target_port": int(os.environ["DOCS_SHOTS_TARGET_PORT"]),
            "tumult": str(WORK / "bin/tumult"),
            "password": self.password,
            "token": self.token,
            "ingest_token": self.ingest,
        }
        path = WORK / "stack.json"
        path.touch(mode=0o600)
        path.write_text(json.dumps(stack), encoding="utf-8")

    def env(self) -> dict:
        """The settings of tumultd in the demo, on the paths of the work dir."""
        connected = self.connectors.is_file()
        return {
            **({"TUMULT_CONNECTORS_FILE": str(self.connectors)} if connected else {}),
            "PATH": os.environ["PATH"],
            "HOME": str(WORK / "daemon-home"),
            "DOCKER_HOST": f"unix://{WORK / 'no-docker.sock'}",
            "USER": "kronika",
            "TUMULT_LAKE_PATH": str(self.lake),
            "TUMULT_TOOL_POLICY": str(self.policy),
            "TUMULTD_GAMEDAY_TICK_S": "2",
            "KRONIKA_ORG_FILE": str(WORK / "org.yaml"),
            "KRONIKA_MANIFESTS_DIR": str(DEMO / "manifests"),
            "KRONIKA_METRICS_DIR": str(ROOT / "metrics"),
            "KRONIKA_LAKE_DIR": str(WORK / "archive"),
            "KRONIKA_RETENTION_DAYS": "0",
            "KRONIKA_ENTITY_EVENTS": "on",
            "TUMULT_ENVIRONMENT": "demo",
            "KRONIKA_DEMO_SIGN_IN": "1",
            "KRONIKA_OTLP_GRPC_ADDR": self.grpc,
            "KRONIKA_OTLP_HTTP_ADDR": self.http,
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD": self.password,
            "KRONIKA_BOOTSTRAP_TOKEN": self.token,
            "KRONIKA_INGEST_TOKEN": self.ingest,
        }

    def start(self) -> None:
        (WORK / "daemon-home").mkdir(exist_ok=True)
        with (WORK / "tumultd.log").open("a") as log:
            self.process = subprocess.Popen(
                [str(WORK / "bin/tumultd")],
                cwd=WORK / "daemon-home",
                env=self.env(),
                stdout=log,
                stderr=subprocess.STDOUT,
            )
        request = urllib.request.Request(
            f"http://{self.http}/healthz",
            headers={"Authorization": f"Bearer {self.token}"},
        )
        for _ in range(240):
            if self.process.poll() is not None:
                break
            try:
                with urllib.request.urlopen(request, timeout=3):
                    return
            except OSError:
                time.sleep(0.5)
        log_text = (WORK / "tumultd.log").read_text(errors="replace")
        raise SystemExit(f"tumultd did not start:\n{log_text[-3000:]}")

    def connect(self) -> None:
        """Start again as `COMPOSE_PROFILES=incident-stand-ins make demo` does."""
        self.stop()
        self.connectors.touch(mode=0o600)
        self.connectors.write_text(stand_ins(), encoding="utf-8")
        self.start()

    def stop(self) -> None:
        if self.process is None or self.process.poll() is not None:
            return
        self.process.send_signal(signal.SIGTERM)
        try:
            self.process.wait(timeout=60)
        except subprocess.TimeoutExpired:
            # It waits for its running run, which holds a fault for minutes.
            # Nothing of this stack is kept.
            self.process.kill()
            self.process.wait()

    def seed(self) -> None:
        """The seed of the demo, against this daemon."""
        script = on_this_host(
            seed_script(COMPOSE.read_text(encoding="utf-8")), f"http://{self.http}"
        )
        env = {
            **os.environ,
            "PATH": f"{WORK / 'bin'}:{os.environ['PATH']}",
            "HOME": str(WORK / "seed-home"),
            "USER": "docs",
            "LOGNAME": "docs",
            "TUMULT_OTEL_ENABLED": "true",
            "OTEL_EXPORTER_OTLP_ENDPOINT": f"http://{self.grpc}",
            "OTEL_EXPORTER_OTLP_HEADERS": f"authorization=Bearer {self.ingest}",
            "OTEL_SERVICE_NAME": "tumult",
            "TUMULT_DAEMON_URL": f"http://{self.http}",
            "TUMULT_DAEMON_TOKEN": self.token,
            "KRONIKA_INGEST_TOKEN": self.ingest,
            "DEMO_PASSWORD": self.password,
            "GAMEDAY_FILE": str(DEMO / "gamedays/platform-resilience.gameday.toon"),
            "EXPERIMENTS_DIR": str(DEMO / "experiments"),
        }
        (WORK / "seed-home").mkdir(exist_ok=True)
        with (WORK / "seed.log").open("w") as log:
            done = subprocess.run(
                ["sh", "-c", script], cwd=WORK, env=env, stdout=log, stderr=log
            )
        said = (WORK / "seed.log").read_text(errors="replace")
        for line in re.findall(r"^=== seed: .*$", said, re.M):
            sys.stdout.write(f"   {line[4:]}\n")
        # The GameDay of the seed may wait for an administrator who did not
        # launch it, which the seed has none of: finish_gameday() of data.py
        # approves what waits.
        lost = re.findall(r"^=== seed: (.* FAILED: .*)$", said, re.M)
        if done.returncode or any(
            not x.startswith("gameday FAILED: POST") for x in lost
        ):
            raise SystemExit(f"the seed failed:\n{said[-3000:]}")


def pictures(daemon: Daemon, names: list[str]) -> int:
    """Take each group of the stack `docs`; how many failed."""
    out = os.environ["DOCS_SHOTS_OUT"]
    stack = data.Stack(WORK)
    wanted = shots.wanted("docs", names)
    failed = 0
    for group in shots.groups("docs"):
        entries = [shot for shot in wanted if shot["group"] == group["name"]]
        if group["name"] == STOPPED:
            daemon.stop()
        if group["name"] == SIGNALS:
            daemon.connect()
        # The data of a later group stands on the data of the ones before it.
        build = getattr(data, f"group_{group['name'].replace('-', '_')}", None)
        if build:
            step(f"the data of the group {group['name']}")
            try:
                data.keep_ids(stack, build(stack) or {})
            except SystemExit as error:
                sys.stdout.write(f"   FAIL: the data of {group['name']}: {error}\n")
                failed += 1
        if not entries:
            continue
        step(f"the pictures of the group {group['name']}")
        failed += cast.terminals(stack, entries)
        failed += shots.take(WORK, out, entries)
    return failed


def main() -> int:
    what, *rest = sys.argv[1:] or ["help"]
    if what not in ("pictures", "cast"):
        sys.stderr.write(__doc__)
        return 2
    daemon = Daemon()
    daemon.files()
    step("start tumultd")
    daemon.start()
    try:
        step("run the seed of the demo")
        daemon.seed()
        if what == "cast":
            data.group_docs(data.Stack(WORK))
            step(f"record the terminal demo into {rest[0]}")
            return cast.record(WORK, Path(rest[0]))
        failed = pictures(daemon, rest)
        if os.environ.get("DOCS_SHOTS_KEEP") == "1":
            daemon.start()
            step(f"Krönika stays up on http://{daemon.http}; Ctrl-C stops it")
            try:
                signal.pause()
            except KeyboardInterrupt:
                step("stop")
        return 1 if failed else 0
    finally:
        daemon.stop()


if __name__ == "__main__":
    sys.exit(main())
