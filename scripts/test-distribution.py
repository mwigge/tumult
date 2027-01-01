#!/usr/bin/env python3
"""Regression checks for deployment contracts and installer failure handling."""

import contextlib
import hashlib
import importlib.util
import io
import json
import os
import pty
import re
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import time
import tomllib
import unittest
import zipfile
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread

ROOT = Path(__file__).resolve().parents[1]
DEMO = ROOT / "docker/docker-compose.demo.yml"
KRONIKA = ROOT / "docker/docker-compose.kronika.yml"
LABS = ROOT / "docker/docker-compose.labs.yml"
COLLECTOR = ROOT / "docker/tumult-collector"
# The demo, Krönika and the learn labs are one compose project, started from
# the repository root with the values of .env.
ONE_STACK = (
    "docker compose --env-file .env -p tumult-demo"
    " -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml"
    " -f docker/docker-compose.labs.yml"
)
# The start script of the stack, for make demo and install.sh.
LAUNCHER = ROOT / "scripts/demo-up.sh"
# The old Krönika from before 3.1.0, a compose project of its own.
OLD_KRONIKA = (
    "docker compose --env-file .env -p tumult-kronika"
    " -f docker/docker-compose.kronika.yml --profile forecast down"
)
# A token the stand-in daemon makes for the user of tumult-mcp.
MADE_TOKEN = "kro_made_for_u-new_0123456789abcdef"

# A stand-in for docker. It logs each call on one line to STUB_LOG, and the
# environment each compose call sees to STUB_ENV_LOG. It answers the calls
# whose output the scripts read: the memory of Docker (STUB_MEM), the holder
# of 14318 (STUB_PS), the services of the stack that have a container
# (STUB_THERE), an old Krönika project (STUB_OLD, STUB_OLD_VOLUMES),
# the running containers with their ports (STUB_CONTAINERS), the compose
# config of the stack (STUB_CONFIG, with each ${NAME:-port} filled in as
# compose does) and the API of tumultd, asked with curl inside its
# container. The token of a request comes on stdin, as `curl -H @-` reads
# it, and goes to STUB_AUTH_LOG with the method and the path. So does the
# body of a sign-in, as `curl -d @-` reads it: STUB_PEOPLE holds the people of
# Krönika with their passwords as JSON; without it, admin and bob of a new
# demo have the DEMO_PASSWORD of .env, or admin. STUB_DATA is the volume of
# an earlier demo on the machine.
STUB_DOCKER = r"""
import json
import os
import re
import sys

ENV = os.environ
ARGS = sys.argv[1:]
TEXT = " ".join(ARGS)
ME = (
    '{"auth_required":true,"authenticated":true,"env_scopes":[],'
    '"must_change":true,"role":"operator","username":"demo-mcp"}'
)


# The values of the .env of the folder.
def dotenv():
    if not os.path.exists(".env"):
        return {}
    lines = open(".env").read().splitlines()
    return dict(line.split("=", 1) for line in lines if "=" in line)


# The people of Krönika, each with the password that signs in.
def people():
    first = dotenv().get("DEMO_PASSWORD") or "admin"
    given = ENV.get("STUB_PEOPLE")
    return json.loads(given) if given else {"admin": first, "bob": first}


def users():
    names = {"demo-mcp": "u-old", **{name: "u-" + name for name in people()}}
    return json.dumps(
        {"users": [
            {"created_at_ns": 1, "disabled": False, "env_scopes": [], "id": key,
             "must_change": False, "role": "admin", "username": name}
            for name, key in names.items()
        ]},
        separators=(",", ":"),
    )


def log(name, line):
    with open(ENV.get(name, os.devnull), "a") as out:
        out.write(line + "\n")


def api(method, path, body, token):
    if path == "/api/auth/login":
        asked = json.loads(body)
        name = asked["username"]
        print("200" if people().get(name) == asked["password"] else "401", end="")
        return 0
    if path == "/healthz":
        return 7 if ENV.get("STUB_DAEMON_DOWN") else 0
    if path == "/api/me":
        known = token and token == ENV.get("STUB_VALID_TOKEN")
        print(ENV.get("STUB_ME", ME) if known else '{"authenticated":false}')
        return 0
    if (method, path) == ("POST", "/api/users"):
        if ENV.get("STUB_USER_EXISTS"):
            return 22
        print('{"id":"u-new","must_change":false,"one_time_password":"x",'
              '"role":"operator","username":"demo-mcp"}')
        return 0
    if (method, path) == ("GET", "/api/users"):
        if ENV.get("STUB_DAEMON_DOWN"):
            return 7
        print(users())
        return 0
    if (method, path) == ("POST", "/api/tokens"):
        user = json.loads(body)["user_id"]
        print(json.dumps({"id": "t-1", "token": f"kro_made_for_{user}_0123456789abcdef"},
                         separators=(",", ":")))
        return 0
    return 0


def interpolate(text):
    # Each ${NAME:-port}: the environment first, then the .env of the
    # folder, then the default, as compose fills them in.
    given = dotenv()
    return re.sub(
        r"\$\{(\w+):-([^}]*)\}",
        lambda name: ENV.get(name[1]) or given.get(name[1]) or name[2],
        text,
    )


log("STUB_LOG", "docker " + TEXT)
fails = ENV.get("MOCK_DOCKER_FAILS")
if ENV.get("MOCK_FAILURE") == "docker" or (fails and fails in TEXT):
    sys.exit(23)
if ARGS[:1] == ["compose"]:
    seen = " ".join(
        f"{key}={ENV.get(key, '')}"
        for key in ("SIGNOZ", "COMPOSE_PROFILES", "TUMULT_MCP_DAEMON_TOKEN")
    )
    log("STUB_ENV_LOG", f"{TEXT} | {seen}")
    if ARGS[-2:] == ["config", "--services"]:
        print("\n".join(ENV.get("STUB_SERVICES", "tumultd seed tumult-mcp").split()))
        sys.exit(0)
    if ARGS[-3:] == ["config", "--format", "json"]:
        print(interpolate(ENV.get("STUB_CONFIG", '{"services":{}}')))
        sys.exit(0)
if ARGS[:1] == ["info"]:
    if "--format" in ARGS:
        print(ENV.get("STUB_MEM", str(64 << 30)))
    sys.exit(0)
if ARGS[:1] == ["ps"]:
    if "label=com.docker.compose.project=tumult-kronika" in TEXT:
        print(ENV.get("STUB_OLD", ""))
    elif "label=com.docker.compose.service=" in TEXT:
        service = TEXT.split("com.docker.compose.service=")[1].split()[0]
        ours = "label=com.docker.compose.project=tumult-demo " in TEXT
        there = ours and service in ENV.get("STUB_THERE", "").split()
        print(f"id-of-{service}" if there else "")
    elif "publish=14318" in TEXT:
        print(ENV.get("STUB_PS", ""))
    elif "{{.Ports}}" in TEXT:
        print(ENV.get("STUB_CONTAINERS", ""))
    sys.exit(0)
if ARGS[:2] == ["volume", "ls"]:
    ours = "label=com.docker.compose.project=tumult-demo" in TEXT
    print(ENV.get("STUB_DATA" if ours else "STUB_OLD_VOLUMES", ""))
    sys.exit(0)
KEY_FILE = "/data/keys/signoz"
if "exec" in ARGS and KEY_FILE in TEXT:
    if "cat" in ARGS:
        print(ENV.get("STUB_KEY", ""))
    else:
        log("STUB_KEY_LOG", sys.stdin.read().strip())
    sys.exit(0)
if "exec" in ARGS and "curl" in ARGS:
    given = sys.stdin.read()
    token = given.split("Bearer ", 1)[1].strip() if "Bearer " in given else ""
    path = [a for a in ARGS if a.startswith("http://")][-1].split(":4318", 1)[1]
    sends = "POST" if "-d" in ARGS else "GET"
    method = ARGS[ARGS.index("-X") + 1] if "-X" in ARGS else sends
    body = ARGS[ARGS.index("-d") + 1] if "-d" in ARGS else ""
    if body == "@-":
        body = given
        token = json.loads(body)["username"]
    log("STUB_AUTH_LOG", f"{method} {path} {token}")
    sys.exit(api(method, path, body, token))
"""


def stub_checkout(repo, stub):
    """Put the launcher and what it calls into the checkout `repo`, and the
    stand-in docker and sleep into the folder `stub`. The fault sweep and
    the import of the dashboards only log their call."""
    (repo / "scripts").mkdir(parents=True, exist_ok=True)
    shutil.copy(LAUNCHER, repo / "scripts/demo-up.sh")
    shutil.copy(ROOT / ".env.example", repo / ".env.example")
    logged = '#!/bin/sh\necho "{name} $* SIGNOZ=$SIGNOZ" >> "$STUB_LOG"\n'
    (repo / "scripts/demo-check.sh").write_text(logged.format(name="demo-check"))
    dashboards = repo / "docker/signoz/dashboards"
    dashboards.mkdir(parents=True, exist_ok=True)
    (dashboards / "import-dashboards.sh").write_text(
        logged.format(name="import-dashboards")
    )
    # A SigNoz that takes the key GOOD-KEY and makes the key NEW-KEY.
    (repo / "docker/signoz/read-key.sh").write_text(
        'if [ "$1" = --check ]; then read -r key; [ "$key" = GOOD-KEY ]; exit; fi\n'
        'echo "read-key $* $SIGNOZ_EMAIL" >> "$STUB_LOG"\n'
        '[ -z "${STUB_NO_KEY:-}" ] || { echo "it has no role" >&2; exit 1; }\n'
        "echo NEW-KEY\n"
    )
    stub.mkdir(parents=True, exist_ok=True)
    docker = stub / "docker"
    docker.write_text(f"#!{sys.executable}\n{STUB_DOCKER}")
    docker.chmod(0o755)
    sleep = stub / "sleep"
    sleep.write_text("#!/bin/sh\nexit 0\n")
    sleep.chmod(0o755)


def run_on_a_terminal(command, **options):
    """subprocess.run with a terminal as the output of the command."""
    ours, theirs = pty.openpty()
    shown = []

    def read():
        # A read fails once the command has closed its end.
        with contextlib.suppress(OSError):
            while part := os.read(ours, 4096):
                shown.append(part)

    reader = Thread(target=read)
    reader.start()
    try:
        result = subprocess.run(
            command, stdout=theirs, stderr=subprocess.PIPE, text=True, **options
        )
    finally:
        os.close(theirs)
        reader.join(timeout=10)
        os.close(ours)
    result.stdout = b"".join(shown).decode().replace("\r\n", "\n")
    return result


def run_on_a_pipe(command, **options):
    """subprocess.run with pipes as the output of the command."""
    return subprocess.run(command, capture_output=True, text=True, **options)


# What the launcher and the installer print for the password of a new demo,
# and for one that a person chose when their output is not a terminal.
SHOWN = "  User:      admin\n  Password:  admin\n"
SIGNOZ_SHOWN = "  User:      admin@tumult.local\n  Password:  Tumult-local-1\n"
NOT_SHOWN = "Password:  not shown: this output is not a terminal\n"


class DistributionTests(unittest.TestCase):
    def kubernetes_mcp_argv(self):
        image = (ROOT / "docker/Dockerfile.tumult-mcp").read_text()
        manifest = (ROOT / "deploy/k8s/tumult-mcp.yaml").read_text()
        entrypoint = json.loads(re.search(r"^ENTRYPOINT (.+)$", image, re.M)[1])
        args = json.loads(re.search(r"^\s+args: (.+)$", manifest, re.M)[1])
        command = re.search(r"^\s+command: (.+)$", manifest, re.M)
        return (json.loads(command[1]) if command else entrypoint) + args

    def test_container_and_kubernetes_arguments_compose(self):
        argv = self.kubernetes_mcp_argv()
        flags = [arg for arg in argv if arg.startswith("--")]
        self.assertEqual(len(flags), len(set(flags)), argv)
        self.assertEqual(argv[argv.index("--host") + 1], "0.0.0.0")

    def test_kubernetes_keeps_the_init_of_the_mcp_image(self):
        # A pod command replaces the image entrypoint, tini included.
        argv = self.kubernetes_mcp_argv()
        self.assertEqual(argv[:3], ["/usr/bin/tini", "--", "tumult-mcp"])

    def mcp_deployments(self):
        """Each way tumult-mcp is shipped to run: its file, the home of the
        server (the lake is in `.tumult` there), the workspace it sets and
        the folders that are kept."""
        manifest = (ROOT / "deploy/k8s/tumult-mcp.yaml").read_text()
        value = r"- name: {}\n\s+value: (.+)$"
        yield (
            "deploy/k8s/tumult-mcp.yaml",
            re.search(value.format("HOME"), manifest, re.M)[1],
            re.search(value.format("TUMULT_MCP_WORKSPACE"), manifest, re.M),
            re.findall(r"mountPath: ([^ }]+)", manifest),
        )
        unit = (ROOT / "deploy/systemd/tumult-mcp.service").read_text()
        state = re.search(r"^StateDirectory=(.+)$", unit, re.M)[1].split()
        yield (
            "deploy/systemd/tumult-mcp.service",
            re.search(r"^Environment=HOME=(.+)$", unit, re.M)[1],
            re.search(r"^Environment=TUMULT_MCP_WORKSPACE=(.+)$", unit, re.M),
            [f"/var/lib/{folder}" for folder in state],
        )
        for path in (DEMO, ROOT / "docker/docker-compose.tumult.yml"):
            service = self.compose_service(path, "tumult-mcp")
            yield (
                path.relative_to(ROOT).as_posix(),
                "/home/tumult",
                re.search(r"^      TUMULT_MCP_WORKSPACE: (.+)$", service, re.M),
                re.findall(r"^      - [^\s:]+:(/[^:\s]+)", service, re.M),
            )

    @staticmethod
    def compose_service(path, name):
        """The lines of one service of a compose file."""
        text = path.read_text().split(f"\n  {name}:\n", 1)[1]
        return re.split(r"^ {0,2}\S", text, maxsplit=1, flags=re.M)[0]

    def test_each_deployment_gives_tumult_mcp_a_workspace_of_its_own(self):
        # The tools read and write files in the workspace. `/` would be every
        # file of the server, and the folder of the lake every evidence.
        for name, home, workspace, kept in self.mcp_deployments():
            with self.subTest(file=name):
                self.assertIsNotNone(workspace, "no TUMULT_MCP_WORKSPACE")
                folder, lake = Path(workspace[1]), Path(home) / ".tumult"
                self.assertTrue(folder.is_absolute(), folder)
                self.assertFalse(lake.is_relative_to(folder), folder)
                self.assertFalse(folder.is_relative_to(lake), folder)
                # A journal outlives the container or the service.
                self.assertTrue(
                    any(Path(path).is_relative_to(folder) for path in kept),
                    f"{folder} is not one of {kept}",
                )

    def test_tumult_mcp_answers_to_the_names_its_shipped_clients_use(self):
        # The server refuses a request to a host name it does not know, so a
        # deployment must name each one its own clients call it by.
        manifest = (ROOT / "deploy/k8s/tumult-mcp.yaml").read_text()
        tumult = ROOT / "docker/docker-compose.tumult.yml"
        for settings, setting, clients in (
            (
                self.compose_service(DEMO, "tumult-mcp"),
                r"^      TUMULT_MCP_ALLOWED_HOSTS: (.+)$",
                (ROOT / "docker/docker-compose.labs.yml").read_text(),
            ),
            (
                self.compose_service(tumult, "tumult-mcp"),
                r"^      TUMULT_MCP_ALLOWED_HOSTS: (.+)$",
                (ROOT / "docker/docker-compose.aqe.yml").read_text(),
            ),
            (
                manifest,
                r"- name: TUMULT_MCP_ALLOWED_HOSTS\n\s+value: (.+)$",
                manifest,
            ),
        ):
            called = set(re.findall(r"http://([\w.-]+):3100\b", clients))
            with self.subTest(called=called):
                self.assertTrue(called)
                named = re.search(setting, settings, re.M)
                self.assertIsNotNone(named, "no TUMULT_MCP_ALLOWED_HOSTS")
                self.assertLessEqual(called, set(named[1].split(",")))

    def test_the_mcp_server_starts_in_its_workspace(self):
        # An older server has no setting: its workspace is the start folder.
        manifest = (ROOT / "deploy/k8s/tumult-mcp.yaml").read_text()
        self.assertRegex(manifest, r"(?m)^\s+workingDir: /workspace$")
        self.assertIn("/tmp", re.findall(r"mountPath: ([^ }]+)", manifest))
        unit = (ROOT / "deploy/systemd/tumult-mcp.service").read_text()
        workspace = re.search(r"TUMULT_MCP_WORKSPACE=(.+)$", unit, re.M)[1]
        self.assertIn(f"\nWorkingDirectory={workspace}\n", unit)
        image = (ROOT / "docker/Dockerfile.tumult-mcp").read_text()
        self.assertRegex(image, r"(?m)^WORKDIR /workspace$")
        # A container of the CLI image starts in `/`.
        release = (ROOT / ".github/workflows/release.yml").read_text()
        for line in release.splitlines():
            if " -p " in line and " mcp serve " in line:
                self.assertIn(" -w /workspace ", line)

    def test_each_deployment_asks_a_daemon_who_a_token_names(self):
        # Without a daemon a server over HTTP only reads. The demo, the
        # Kubernetes file and the systemd unit have one beside them.
        demo = self.compose_service(DEMO, "tumult-mcp")
        self.assertIn("      TUMULT_DAEMON_URL: http://tumultd:4318\n", demo)
        manifest = (ROOT / "deploy/k8s/tumult-mcp.yaml").read_text()
        self.assertIn(
            "- name: TUMULT_DAEMON_URL\n              value: http://tumultd:4318\n",
            manifest,
        )
        daemon = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        self.assertIn("kind: Service\nmetadata:\n  name: tumultd\n", daemon)
        self.assertIn("{ name: http, port: 4318,", daemon)
        # Plain HTTP off loopback needs the word of the operator.
        self.assertIn('      TUMULT_DAEMON_INSECURE: "1"\n', demo)
        self.assertIn(
            '- name: TUMULT_DAEMON_INSECURE\n              value: "1"\n', manifest
        )
        unit = (ROOT / "deploy/systemd/tumult-mcp.service").read_text()
        host = (ROOT / "deploy/systemd/tumultd.service").read_text()
        address = re.search(r"^Environment=KRONIKA_OTLP_HTTP_ADDR=(.+)$", host, re.M)[1]
        self.assertIn(f"\nEnvironment=TUMULT_DAEMON_URL=http://{address}\n", unit)

    def test_a_file_with_no_daemon_beside_it_says_that_its_server_needs_one(self):
        path = ROOT / "docker/docker-compose.tumult.yml"
        words = " ".join(path.read_text().replace("#", " ").split())
        self.assertNotIn("\n  tumultd:\n", path.read_text())
        self.assertIn("This file starts no daemon, and the server needs one", words)
        # A user names a daemon of their own.
        service = self.compose_service(path, "tumult-mcp")
        self.assertIn("      TUMULT_DAEMON_URL: ${TUMULT_MCP_DAEMON_URL:-}\n", service)
        # Every caller sees the public link, and the URL of the daemon may hold
        # a login or a name that only this network knows.
        self.assertIn(
            "      TUMULT_MCP_KRONIKA_URL: ${TUMULT_MCP_KRONIKA_URL:-}\n", service
        )

    def test_no_shipped_stack_calls_tumult_mcp_with_a_shared_token(self):
        # A server over HTTP does not start with a shared token. Agentic QE
        # reads its own token from a setting of this name: the token for MCP
        # of a user, and nothing without one.
        client = "docker/docker-compose.aqe.yml"
        self.assertIn(
            "      TUMULT_MCP_TOKEN: ${AQE_MCP_TOKEN:-}\n", (ROOT / client).read_text()
        )
        folders = ("docker", "deploy", "demo", "labs", "scripts", ".github", "examples")
        folders += ("chaos-lab", "perf-lab", "dr-lab", "resilience-lab", "gamedays")
        listed = subprocess.run(
            ["git", "-C", str(ROOT), "ls-files", "--", *folders]
            + ["Makefile", ".env.example", "start.sh", "install.sh"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.split("\n")
        named = set()
        for name in filter(None, listed):
            path = ROOT / name
            is_test = "/tests/" in name or path.name.startswith("test-")
            if is_test or path.suffix == ".md" or not path.is_file():
                continue
            text = path.read_bytes().decode(errors="replace")
            if re.search(r"(?:TUMULT|LAB)_MCP_TOKEN\b", text):
                named.add(name)
        # The proof of the tour and of make demo look for the setting, to
        # say that tumult-mcp has none.
        checks = {"scripts/proof/tour/check.py", "scripts/proof/demo-up/check.py"}
        self.assertEqual(named, {client} | checks)

    def test_each_caller_that_starts_a_run_over_mcp_has_the_token_of_a_user(self):
        # Each file that asks tumult-mcp for a run, and where its token comes
        # from. gameday-demo.sh asks for its runs: it makes a user
        # and a token for MCP in a daemon of its own.
        source = {
            "labs/engine/tour/mcp.py": "LAB_MCP_TOKEN_FILE",
            "scripts/slo-dora-check.py": '"MCP_TOKEN"',
            "demo/proof/validate.py": "/lab-daemon/demo-tour.token",
            "scripts/demo-check.sh": "/lab-daemon/demo-tour.token",
        }
        for name, token in source.items():
            with self.subTest(file=name):
                text = (ROOT / name).read_text()
                self.assertIn(token, text)
                self.assertNotIn("TUMULT_MCP_TOKEN", text)

    def test_the_demo_names_only_files_tumult_mcp_has_in_its_workspace(self):
        service = self.compose_service(DEMO, "tumult-mcp")
        workspace = re.search(r"TUMULT_MCP_WORKSPACE: (.+)$", service, re.M)[1]
        mounts = re.findall(r"^      - [^\s:]+:(/[^:\s]+)", service, re.M)
        callers = {
            "labs/engine/tour/lessons.py": (2, r'^\w+_DIR = "(/[^"]+)"$'),
            "scripts/slo-dora-check.py": (1, r'^\w+ = "(/[^"]+\.toon)"$'),
        }
        for caller, (least, named) in callers.items():
            paths = re.findall(named, (ROOT / caller).read_text(), re.M)
            self.assertGreaterEqual(len(paths), least, caller)
            for path in map(Path, paths):
                with self.subTest(file=caller, path=path.as_posix()):
                    self.assertTrue(path.is_relative_to(workspace))
                    self.assertTrue(any(path.is_relative_to(m) for m in mounts))

    def test_daemon_packages_script_plugins_and_network_helper(self):
        image = (ROOT / "docker/Dockerfile.tumultd").read_text()
        self.assertRegex(image, r"cargo build[^\n]+-p tumult-net")
        self.assertRegex(
            image, r"COPY --from=builder .*/tumult-net-proxyd /usr/local/bin/"
        )
        # The plugins run from the binary; the folder stays for the steps
        # that name a plugin script by its path.
        self.assertRegex(image, r"COPY plugins/ /opt/tumult/plugins/")
        self.assertNotIn("TUMULT_PLUGIN_PATH", image)

    def test_daemon_image_runs_an_init_that_reaps_orphans(self):
        # The daemon runs process experiments; a process they leave behind
        # goes to PID 1 when its parent ends. scripts/smoke-daemon-image.sh
        # proves the reaping on the built image.
        image = (ROOT / "docker/Dockerfile.tumultd").read_text()
        self.assertRegex(image, r"apt-get install[^\n]*(\\\n[^\n]*)*\btini\b")
        entrypoint = json.loads(re.search(r"^ENTRYPOINT (.+)$", image, re.M)[1])
        self.assertEqual(entrypoint, ["/usr/bin/tini", "--"])
        command = json.loads(re.search(r"^CMD (.+)$", image, re.M)[1])
        self.assertEqual(command, ["tumultd"])

    def test_cli_image_runs_an_init_that_reaps_orphans(self):
        # The CLI image runs experiments as well, so PID 1 must reap a
        # process that a step leaves behind, as in the daemon image.
        image = (ROOT / "docker/Dockerfile.tumult").read_text()
        self.assertRegex(image, r"apt-get install[^\n]*(\\\n[^\n]*)*\btini\b")
        entrypoint = json.loads(re.search(r"^ENTRYPOINT (.+)$", image, re.M)[1])
        self.assertEqual(entrypoint, ["/usr/bin/tini", "--", "tumult"])
        command = json.loads(re.search(r"^CMD (.+)$", image, re.M)[1])
        self.assertEqual(command, ["--help"])

    def test_cli_image_has_the_postgres_client_of_the_demo_server(self):
        # The demo runs the DR examples in the MCP image, which is built on
        # this one: the DR actions of tumult-db-postgres call psql, pg_dump
        # and pg_restore. pg_dump refuses a server of a newer major, and a
        # newer pg_dump writes settings an older server refuses on restore.
        # So the image installs the client of the major the demo servers
        # run, from the PostgreSQL apt repository: Debian has one major.
        compose = (ROOT / "docker/docker-compose.demo.yml").read_text()
        majors = set(re.findall(r"^\s+image: postgres:(\d+)\b", compose, re.M))
        self.assertEqual(len(majors), 1, majors)
        image = (ROOT / "docker/Dockerfile.tumult").read_text()
        runtime = image.split(" AS runtime", 1)[1]
        installs = re.findall(r"apt-get install((?:[^\n]*\\\n)*[^\n]*)", runtime)
        packages = " ".join(installs).replace("\\", " ").split()
        clients = [name for name in packages if name.startswith("postgresql-client")]
        self.assertEqual(clients, [f"postgresql-client-{majors.pop()}"])
        repository = "/usr/share/postgresql-common/pgdg/apt.postgresql.org.sh -y"
        self.assertIn(repository, runtime)
        self.assertLess(runtime.index(repository), runtime.index(clients[0]))

    def test_demo_app_follows_the_server_of_the_demo_pair_that_takes_writes(self):
        # The failover example promotes the standby: the app names both
        # servers and asks for the one that takes writes, so it follows.
        # The standby comes first: after the promote the app finds it
        # without a lookup of the name of the stopped primary, which can
        # take seconds. So the standby must run whenever the app runs.
        compose = (ROOT / "docker/docker-compose.demo.yml").read_text()
        app = compose.split("    container_name: demo-app", 1)[1]
        url = re.search(r"^\s+DATABASE_URL: (.+)$", app, re.M)[1]
        self.assertEqual(
            url,
            "postgres://demo:demo@demo-postgres-standby:5432,demo-postgres:5432"
            "/orders?target_session_attrs=read-write",
        )
        depends = app.split("    depends_on:", 1)[1].split("    healthcheck:", 1)[0]
        self.assertIn("      demo-postgres-standby:\n", depends)
        standby = compose.split("    container_name: demo-postgres-standby", 1)[1]
        self.assertIn("pg_basebackup -h demo-postgres", standby.split("\n\n", 1)[0])

    def test_demo_app_reports_in_the_environment_of_the_demo(self):
        # The Star Map of demo-check reads env=demo: the calls of the app
        # to its database show there only from an app in that environment.
        compose = (ROOT / "docker/docker-compose.demo.yml").read_text()
        app = compose.split("    container_name: demo-app", 1)[1].split("\n\n", 1)[0]
        attrs = re.search(r"^\s+OTEL_RESOURCE_ATTRIBUTES: (.+)$", app, re.M)
        self.assertIsNotNone(attrs, "demo-app sets OTEL_RESOURCE_ATTRIBUTES")
        self.assertIn("deployment.environment.name=demo", attrs[1].split(","))

    def test_demo_check_has_no_collector_and_no_compose_file_of_its_own(self):
        # The collector of the stack sends to tumultd of the stack, and
        # demo-check checks that Krönika: there is no second one to send to.
        self.assertFalse((ROOT / "docker/docker-compose.demo-check.yml").exists())
        self.assertFalse((ROOT / "docker/tumult-collector/check.yaml").exists())
        # The release notes and the changelog record the past.
        found = subprocess.run(
            ["git", "-C", str(ROOT), "grep", "--untracked", "-l", "-F"]
            + ["docker-compose.demo-check.yml", "--", "."]
            + [":!CHANGELOG.md", ":!docs/releases", ":!scripts/test-*.py"],
            capture_output=True,
            text=True,
            timeout=30,
        )
        self.assertEqual(found.stdout, "")

    def test_mcp_image_runs_the_server_under_the_init_of_its_base(self):
        # The MCP image is built on the CLI image, which installs tini.
        image = (ROOT / "docker/Dockerfile.tumult-mcp").read_text()
        self.assertIn("ARG BASE=tumult\nFROM ${BASE}\n", image)
        entrypoint = json.loads(re.search(r"^ENTRYPOINT (.+)$", image, re.M)[1])
        self.assertEqual(entrypoint, ["/usr/bin/tini", "--", "tumult-mcp"])
        command = json.loads(re.search(r"^CMD (.+)$", image, re.M)[1])
        self.assertEqual(command, ["--transport", "http", "--host", "0.0.0.0"])

    def test_release_commands_keep_the_init_of_the_images(self):
        # `docker run --entrypoint` replaces tini as well, so an override
        # names tini and puts the program after `--`.
        release = (ROOT / ".github/workflows/release.yml").read_text()
        for override in re.findall(r"--entrypoint (\S+)", release):
            with self.subTest(override=override):
                self.assertEqual(override, "/usr/bin/tini")

    def test_systemd_unit_runs_a_binary_the_release_archive_ships(self):
        release = (ROOT / ".github/workflows/release.yml").read_text()
        copy = re.search(r'^\s+cp (.+) "\$\{ARCHIVE\}/"$', release, re.M)[1]
        shipped = re.findall(r"/release/([\w-]+)", copy)
        self.assertIn("tumult", shipped)
        unit = (ROOT / "deploy/systemd/tumult-mcp.service").read_text()
        argv = re.search(r"^ExecStart=(.+)$", unit, re.M)[1].split()
        # The release notes install the archive binaries in /usr/local/bin.
        self.assertEqual(str(Path(argv[0]).parent), "/usr/local/bin")
        self.assertIn(Path(argv[0]).name, shipped)
        self.assertEqual(argv[argv.index("--host") + 1], "127.0.0.1")

    def test_the_required_mutation_check_reports_on_every_pull_request(self):
        # "Mutation tests" is a required check of main: a pull request that
        # never gets it can never merge.
        workflow = (ROOT / ".github/workflows/mutants.yml").read_text()
        trigger = re.search(r"^on:\n(.*?)\n\S", workflow, re.M | re.S)[1]
        self.assertNotIn("paths:", trigger)
        check = re.search(
            r"^  \w+:\n    name: Mutation tests\n(.*?)(?=^  \w+:\n|\Z)",
            workflow,
            re.M | re.S,
        )
        self.assertIsNotNone(check, "no job named Mutation tests")
        self.assertIn("    needs: [changes, mutants]\n", check[1])
        self.assertIn("    if: always()\n", check[1])
        self.assertIn(
            'test "$MUTANTS" = success || test "$MUTANTS" = skipped', check[1]
        )

    def test_a_large_change_is_mutated_in_more_parts_than_a_small_one(self):
        # With a fixed number of parts, a part of a large pull request runs
        # past the time limit of its job.
        workflow = (ROOT / ".github/workflows/mutants.yml").read_text()
        rule = re.findall(r"^ +(parts=\$\(\(.*|if \[ \"\$parts\" .*)$", workflow, re.M)
        self.assertEqual(len(rule), 3, "no rule for the number of parts")
        script = "\n".join(["lines=$1", *rule, "echo $parts"])
        parts = {
            lines: int(subprocess.check_output(["bash", "-c", script, "_", str(lines)]))
            for lines in (0, 1, 3000, 21820, 200000)
        }
        self.assertEqual(parts, {0: 2, 1: 2, 3000: 14, 21820: 100, 200000: 120})
        self.assertIn(
            "shard: ${{ fromJSON(needs.changes.outputs.shards) }}\n", workflow
        )
        self.assertIn('--shard "$SHARD/$PARTS"', workflow)
        self.assertIn("SHARD: ${{ matrix.shard }}\n", workflow)
        self.assertIn("PARTS: ${{ needs.changes.outputs.parts }}\n", workflow)

    def test_every_tool_a_workflow_installs_with_cargo_is_pinned(self):
        # Without a version, cargo installs the newest release of a tool.
        # That release may need a newer Rust than the workspace toolchain,
        # or change what the tool reports.
        installs = 0
        for workflow in sorted((ROOT / ".github/workflows").glob("*.yml")):
            text = workflow.read_text()
            for line in re.findall(r"^\s*[^#\s].*\bcargo install\b.*$", text, re.M):
                installs += 1
                with self.subTest(workflow=workflow.name, line=line.strip()):
                    self.assertRegex(line, r" --locked\b")
                    version = re.search(r" --version[ =]\"?([^\s\"]+)", line)
                    self.assertIsNotNone(version, "no --version")
                    value = version[1]
                    if value.startswith("$"):
                        name = value.strip("${}")
                        env = re.search(rf"^\s+{name}: (\S+)$", text, re.M)
                        self.assertIsNotNone(env, f"{name} is not set")
                        value = env[1]
                    self.assertRegex(value, r"^\d+\.\d+\.\d+$")
        self.assertGreater(installs, 0)

    def test_the_workspace_manifest_lists_only_what_a_crate_uses(self):
        # Newer cargo warns on every workspace dependency and package field
        # that no crate inherits, and install.sh shows those warnings.
        manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
        members = [
            tomllib.loads((ROOT / member / "Cargo.toml").read_text())
            for member in manifest["workspace"]["members"]
        ]

        def inherited(table):
            return {
                name
                for name, value in table.items()
                if isinstance(value, dict) and value.get("workspace") is True
            }

        used_dependencies = set()
        used_fields = set()
        for crate in members:
            used_fields |= inherited(crate.get("package", {}))
            for key in ("dependencies", "dev-dependencies", "build-dependencies"):
                used_dependencies |= inherited(crate.get(key, {}))
            for target in crate.get("target", {}).values():
                for key in ("dependencies", "dev-dependencies"):
                    used_dependencies |= inherited(target.get(key, {}))
        for name in manifest["workspace"]["dependencies"]:
            with self.subTest(dependency=name):
                self.assertIn(name, used_dependencies)
        for name in manifest["workspace"]["package"]:
            with self.subTest(field=name):
                self.assertIn(name, used_fields)

    def test_a_newer_rust_cannot_fail_the_build_of_a_user(self):
        # A new Rust adds lints and deprecations. Denied in the manifest,
        # they stop install.sh on any toolchain newer than CI's; CI keeps
        # its own -Dwarnings on the pinned toolchain.
        manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
        rust = manifest["workspace"]["lints"]["rust"]
        self.assertNotIn(rust.get("warnings"), ("deny", "forbid"))
        self.assertNotIn(rust.get("deprecated"), ("deny", "forbid"))
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertRegex(ci, r"(?m)^  RUSTFLAGS: -Dwarnings$")

    def test_daemon_templates_disable_automatic_retention(self):
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        unit = (ROOT / "deploy/systemd/tumultd.service").read_text()
        self.assertRegex(manifest, r'name: TUMULTD_RUN_RETENTION_DAYS, value: "0"')
        self.assertIn("Environment=TUMULTD_RUN_RETENTION_DAYS=0\n", unit)

    def test_each_shipped_daemon_says_where_it_runs(self):
        # Who may approve a run follows it: a person their own in the demo,
        # and another person in production.
        demo = KRONIKA.read_text()
        self.assertIn("TUMULT_ENVIRONMENT: ${TUMULT_ENVIRONMENT:-demo}\n", demo)
        self.assertIn("TUMULT_PRODUCTION_ENVIRONMENTS: ", demo)
        self.assertIn(
            "# TUMULT_ENVIRONMENT=demo\n", (ROOT / ".env.example").read_text()
        )
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        self.assertRegex(manifest, r"- name: TUMULT_ENVIRONMENT\n +value: production\n")
        unit = (ROOT / "deploy/systemd/tumultd.service").read_text()
        self.assertIn("Environment=TUMULT_ENVIRONMENT=production\n", unit)

    def test_daemon_uses_packaged_metrics(self):
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        path = re.search(r"name: KRONIKA_METRICS_DIR\s+value: (.+)", manifest)[1]
        image = (ROOT / "docker/Dockerfile.tumultd").read_text()
        self.assertIn(f"COPY metrics/ {path}/", image)

    def test_daemon_workspaces_and_temporary_files_are_writable(self):
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        self.assertIn("workingDir: /data", manifest)
        self.assertIn("runAsUser: 10001", manifest)
        self.assertIn("fsGroup: 10001", manifest)
        mounts = re.findall(r"mountPath: ([^ }]+)", manifest)
        self.assertIn("/data", mounts)
        self.assertIn("/tmp", mounts)
        self.assertRegex(manifest, r"emptyDir: \{ sizeLimit: [^}]+\}")
        unit = (ROOT / "deploy/systemd/tumultd.service").read_text()
        state = re.search(r"^StateDirectory=(.+)$", unit, re.M)[1]
        self.assertIn(f"WorkingDirectory=/var/lib/{state}", unit)

    def test_daemon_probe_credential_can_rotate_separately_from_bootstrap(self):
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        secrets = {}
        for name in ("KRONIKA_BOOTSTRAP_TOKEN", "TUMULTD_PROBE_TOKEN"):
            ref = re.search(
                rf"name: {name}\s+valueFrom:\s+secretKeyRef: \{{ name: ([^,]+), key: ([^ }}]+) \}}",
                manifest,
            )
            self.assertIsNotNone(ref, f"{name} must come from a required Secret")
            secrets[name] = ref.groups()
        self.assertNotEqual(*secrets.values())

    @unittest.skipUnless(shutil.which("curl"), "curl required for real probe execution")
    def test_daemon_probes_authenticate_and_fail_closed(self):
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        commands = []
        for name, endpoint in (
            ("livenessProbe", "/healthz"),
            ("readinessProbe", "/readyz"),
        ):
            probe = manifest.split(f"          {name}:\n", 1)[1]
            probe = probe.split("            initialDelaySeconds:", 1)[0]
            match = re.search(r"command: (\[.+\])", probe)
            self.assertIsNotNone(match, "authenticated probes must use exec")
            command = json.loads(match[1])
            self.assertIn(endpoint, command[-1])
            commands.append(command)
        requests = []

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                token = self.headers.get("Authorization")
                requests.append((self.path, token))
                self.send_response(
                    200 if token == "Bearer synthetic-valid-token" else 401
                )
                self.end_headers()

            def log_message(self, *_args):
                pass

        server = HTTPServer(("127.0.0.1", 0), Handler)
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            for command in commands:
                command[-1] = command[-1].replace(":4318/", f":{server.server_port}/")
                for token, expected in (
                    ("synthetic-valid-token", 0),
                    ("invalid", 22),
                    ("", 1),
                ):
                    with self.subTest(probe=command[-1], token=token):
                        before = len(requests)
                        result = subprocess.run(
                            command,
                            env={**os.environ, "TUMULTD_PROBE_TOKEN": token},
                            capture_output=True,
                            text=True,
                            timeout=5,
                        )
                        self.assertEqual(result.returncode, expected, result.stderr)
                        self.assertEqual(len(requests) - before, 1 if token else 0)
                        if token:
                            self.assertEqual(requests[-1][1], f"Bearer {token}")
        finally:
            server.shutdown()
            thread.join(timeout=5)
            server.server_close()

    def test_every_build_that_ships_takes_the_versions_of_the_lock_file(self):
        # Without --locked, cargo picks new versions when a manifest and its
        # lock file disagree, and no scan of the lock file read those.
        listed = subprocess.run(
            ["git", "ls-files", "-z"], cwd=ROOT, capture_output=True, check=True
        ).stdout.decode()
        files = {
            name
            for name in listed.split("\0")
            if Path(name).name.startswith("Dockerfile")
        }
        files |= {".github/workflows/release.yml", "install.sh"}
        builds = {}
        for name in sorted(files):
            text = (ROOT / name).read_text().replace("\\\n", " ")
            for line in text.splitlines():
                if line.lstrip().startswith("#"):
                    continue
                for command in re.split(r"&&|\|\||;", line):
                    if not re.search(
                        r"\b(cargo|cross) (\S+ )*(build|install)\b", command
                    ):
                        continue
                    builds[name] = builds.get(name, 0) + 1
                    with self.subTest(file=name, command=command.strip()):
                        self.assertRegex(command, r" --locked\b")
        for name, least in {
            ".github/workflows/release.yml": 3,
            "install.sh": 1,
            "docker/Dockerfile.demo-app": 2,
            "docker/Dockerfile.demo-traffic": 2,
            "docker/Dockerfile.tumult": 1,
            "docker/Dockerfile.tumultd": 1,
        }.items():
            self.assertGreaterEqual(builds.get(name, 0), least, name)

    def test_release_archives_include_the_native_network_helper(self):
        release = (ROOT / ".github/workflows/release.yml").read_text()
        for command in ("cargo build --release", "cross build --release"):
            line = next(line for line in release.splitlines() if command in line)
            self.assertIn("-p tumult-net", line)
        for archive in ("ARCHIVE", "ARCHIVE_D"):
            self.assertRegex(
                release,
                rf'cp [^\n]*release/tumult-net-proxyd[^\n]*"\$\{{{archive}\}}/"',
            )

    def test_release_publishes_the_pinned_daemon_image(self):
        release = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertIn("file: docker/Dockerfile.tumultd", release)
        self.assertIn("/tumultd:${{ steps.version.outputs.version }}", release)
        version = re.search(
            r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M
        )[1]
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        self.assertIn(f"image: ghcr.io/mwigge/tumultd:{version}\n", manifest)

    def test_demo_mcp_command_keeps_the_http_transport(self):
        # A compose command replaces the image CMD, so it names the transport
        # itself: without it the server speaks stdio and exits on a closed
        # stdin.
        compose = (ROOT / "docker/docker-compose.demo.yml").read_text()
        service = compose.split("    container_name: demo-mcp", 1)[1]
        command = service.split("    command:", 1)[1].split("\n", 1)[0]
        self.assertIn('"--transport", "http"', command)

    def demo_proof(self):
        spec = importlib.util.spec_from_file_location(
            "demo_proof", ROOT / "demo/proof/validate.py"
        )
        proof = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(proof)
        return proof

    def test_the_demo_proof_sends_the_token_for_mcp_that_lab_setup_made(self):
        proof = self.demo_proof()
        labs = ["exec", "-T", "labs", "cat"]
        self.assertEqual(proof.LABS_CAT[-4:], labs)
        self.assertEqual(proof.LABS_CAT[:2], ["docker", "compose"])
        self.assertEqual(proof.TOUR_TOKEN_FILE, "/lab-daemon/demo-tour.token")
        # Stands in for the labs container: prints the path it is asked for.
        self.assertEqual(proof.mcp_token({}, ["echo"]), "/lab-daemon/demo-tour.token")
        given = {"MCP_TOKEN": " kro_of_the_shell \n"}
        self.assertEqual(proof.mcp_token(given, ["false"]), "kro_of_the_shell")

    def test_the_demo_proof_with_no_token_says_to_run_make_demo(self):
        proof = self.demo_proof()
        # A shared token of an older start is no token of a user.
        for environ in ({}, {"TUMULT_MCP_TOKEN": "shared"}):
            with self.subTest(environ=environ):
                with self.assertRaises(SystemExit) as stopped:
                    proof.mcp_token(environ, ["false"])
                self.assertEqual(
                    str(stopped.exception),
                    "MCP_TOKEN is not set, and the labs of the stack have no token "
                    "for tumult-mcp. Run make demo: it makes one.",
                )

    def test_the_install_docs_name_compose_v2_and_buildx(self):
        # The labs image builds with a second build context: Buildx.
        for path in (ROOT / "README.md", ROOT / "docs/get-started/index.md"):
            with self.subTest(file=path.name):
                text = " ".join(path.read_text().split())
                self.assertIn("Docker with Compose v2 and the Buildx plugin", text)

    def test_authenticated_demo_healthcheck_can_reach_the_api(self):
        compose = (ROOT / "docker/docker-compose.kronika.yml").read_text()
        healthcheck = compose.split("    healthcheck:", 1)[1].split("    restart:", 1)[
            0
        ]
        self.assertIn("Authorization: Bearer", healthcheck)
        self.assertIn("$${KRONIKA_BOOTSTRAP_TOKEN}", healthcheck)

    def test_demo_with_seeded_credentials_only_publishes_loopback(self):
        compose = (ROOT / "docker/docker-compose.kronika.yml").read_text()
        ports = compose.split("    ports:", 1)[1].split("    environment:", 1)[0]
        published = re.findall(r'^\s+- "([^"]+)"$', ports, re.M)
        self.assertTrue(published)
        self.assertTrue(all(port.startswith("127.0.0.1:") for port in published))

    def test_dashboard_import_defaults_to_the_published_signoz_port(self):
        compose = (ROOT / "docker/docker-compose.observability.yml").read_text()
        ui = re.search(r':(\d+):8080"\s+# SigNoz UI$', compose, re.M)[1]
        script = (ROOT / "docker/signoz/dashboards/import-dashboards.sh").read_text()
        default = re.search(r'^SIGNOZ_URL="\$\{1:-([^}]+)\}"$', script, re.M)[1]
        self.assertEqual(default, f"http://localhost:{ui}")

    def run_installer(
        self,
        failure,
        on_path=(),
        path_first=(),
        env=None,
        from_parent=False,
        run=run_on_a_pipe,
    ):
        """Run install.sh in a mock checkout with a home of its own. `on_path`
        names folders under that home to create and put on the PATH, after the
        folders of `path_first`. The result also carries the home, kept until the test ends.
        `run` gives the installer its output: a pipe, or a terminal.
        """
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        # The checkout is a folder named `tumult`. `from_parent` runs the
        # installer from the folder above it, as a second `curl | sh` does.
        root = Path(directory.name) / "tumult"
        (root / ".git").mkdir(parents=True)
        (root / "Cargo.toml").write_text("[workspace]\n# tumult\n")
        release = root / "target/release"
        release.mkdir(parents=True)
        for name in ("tumult", "tumult-net-proxyd"):
            binary = release / name
            binary.write_text('#!/bin/sh\necho stale-binary-executed >> "$MOCK_LOG"\n')
            binary.chmod(0o755)
        mock_bin = root / "bin"
        # The stand-in docker of the launcher; MOCK_DOCKER_FAILS names a
        # compose file whose calls fail.
        stub_checkout(root, mock_bin)
        for command in ("git", "cargo", "make", "cp"):
            mock = mock_bin / command
            # cp logs the call and then copies, so the installer can check
            # what it installed.
            real = 'exec /bin/cp "$@"' if command == "cp" else "exit 0"
            mock.write_text(
                "#!/bin/sh\n"
                f'echo "{command} $*" >> "$MOCK_LOG"\n'
                f'[ "$MOCK_FAILURE" != "{command}" ] || exit 23\n'
                f"{real}\n"
            )
            mock.chmod(0o755)
        home = root / "home"
        home.mkdir()
        extra = []
        for folder in on_path:
            (home / folder).mkdir(parents=True)
            extra.append(str(home / folder))
        log = root / "calls.log"
        log.write_text("")
        # /usr/local/bin is not on this PATH, so the installer never writes
        # outside the mock home. The umask is the usual one: a file that the
        # installer makes without care is readable by everyone.
        result = run(
            ["sh", str(ROOT / "install.sh")],
            cwd=root.parent if from_parent else root,
            env={
                "HOME": str(home),
                "SHELL": "/bin/zsh",
                "PATH": ":".join(
                    [str(mock_bin), *path_first, *extra, "/usr/bin", "/bin"]
                ),
                "MOCK_FAILURE": failure,
                "MOCK_LOG": str(log),
                "STUB_LOG": str(log),
                **(env or {}),
            },
            timeout=10,
            umask=0o022,
        )
        result.home = home
        result.root = root
        return result, log.read_text()

    def test_second_run_updates_the_clone_of_the_first(self):
        result, calls = self.run_installer("", on_path=[".cargo/bin"], from_parent=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"git -C {result.root} pull --ff-only", calls)
        self.assertNotIn("git clone", calls)
        self.assertIn(f"  cd {result.root} ", result.stdout)

    def test_a_clone_that_cannot_update_is_installed_as_it_is(self):
        result, calls = self.run_installer(
            "git", on_path=[".cargo/bin"], from_parent=True
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Could not update", result.stdout)
        self.assertNotIn("git clone", calls)

    def test_a_folder_named_tumult_that_is_no_clone_is_left_alone(self):
        with tempfile.TemporaryDirectory() as directory:
            other = Path(directory) / "tumult"
            other.mkdir()
            (other / "notes.txt").write_text("mine\n")
            stub = Path(directory) / "bin"
            stub.mkdir()
            for command in ("git", "cargo", "docker", "make"):
                (stub / command).write_text("#!/bin/sh\nexit 0\n")
                (stub / command).chmod(0o755)
            result = subprocess.run(
                ["sh", str(ROOT / "install.sh")],
                cwd=directory,
                env={"HOME": directory, "PATH": f"{stub}:/usr/bin:/bin"},
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("is not a Tumult clone", result.stdout)
            self.assertEqual((other / "notes.txt").read_text(), "mine\n")

    def stand_in(self, **programs):
        """A folder with a program for each name, which runs its text."""
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        for name, text in programs.items():
            program = Path(directory.name) / name
            program.write_text(f"#!/bin/sh\n{text}\n")
            program.chmod(0o755)
        return directory.name

    def on_system(self, name, release, file_system="ext2/ext3"):
        """Stand-ins that make the installer see another system: its name
        and its release, and the file system of a folder."""
        return self.stand_in(
            uname=f'case "$1" in -r) echo "{release}" ;; *) echo "{name}" ;; esac',
            stat=f'echo "{file_system}"',
        )

    WSL_2 = "6.18.68.2-microsoft-standard-WSL2"

    def test_installer_on_a_mac_says_what_to_do_and_changes_nothing(self):
        mac = self.on_system("Darwin", "25.1.0")
        result, calls = self.run_installer("", path_first=[mac], on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 1, result.stdout)
        for words in (
            "3.1.3 is the last release for macOS",
            "https://github.com/mwigge/tumult/releases/tag/v3.1.3",
            "ghcr.io/mwigge/tumult",
            "Linux machine",
        ):
            with self.subTest(words=words):
                self.assertIn(words, result.stdout)
        self.assertEqual(calls, "")
        self.assertEqual(list((result.home / ".cargo/bin").iterdir()), [])

    def test_installer_on_a_mac_needs_no_other_program_to_say_so(self):
        mac = self.on_system("Darwin", "25.1.0")
        with tempfile.TemporaryDirectory() as folder:
            result = subprocess.run(
                ["/bin/sh", str(ROOT / "install.sh")],
                cwd=folder,
                env={"HOME": folder, "PATH": mac},
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(list(Path(folder).iterdir()), [])
        self.assertEqual(result.returncode, 1)
        self.assertIn("3.1.3 is the last release for macOS", result.stdout)
        self.assertNotIn("Git is not installed", result.stdout)

    def test_installer_in_wsl_2_installs_without_a_warning(self):
        wsl = self.on_system("Linux", self.WSL_2)
        result, _ = self.run_installer("", path_first=[wsl], on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn("tumult-on-windows-with-wsl", result.stdout)
        self.assertNotIn("warning:", result.stdout)

    def test_installer_in_wsl_warns_on_a_drive_of_windows(self):
        for file_system in ("v9fs", "fuseblk"):
            with self.subTest(file_system=file_system):
                wsl = self.on_system("Linux", self.WSL_2, file_system)
                result, _ = self.run_installer(
                    "", path_first=[wsl], on_path=[".cargo/bin"]
                )
                self.assertEqual(result.returncode, 0, result.stdout)
                start = result.stdout.split("Checking prerequisites", 1)[0]
                self.assertIn("warning: This folder is on a drive of Windows", start)
                self.assertIn("read the passwords", start)
                self.assertIn("cd ~", start)

    def test_installer_warns_that_wsl_1_is_not_enough(self):
        wsl = self.on_system("Linux", "4.4.0-26100-Microsoft")
        result, _ = self.run_installer("", path_first=[wsl], on_path=[".cargo/bin"])
        start = result.stdout.split("Checking prerequisites", 1)[0]
        self.assertIn("warning: This is WSL 1", start)
        self.assertIn("wsl --set-version", start)

    def test_installer_on_linux_says_nothing_of_windows(self):
        linux = self.on_system("Linux", "6.12.0-generic", "v9fs")
        result, _ = self.run_installer("", path_first=[linux], on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertNotIn("WSL", result.stdout)
        self.assertNotIn("Windows", result.stdout)

    def test_installer_puts_tumult_in_a_user_folder_that_is_on_the_path(self):
        # Without write access to /usr/local/bin the command must still work
        # when the installer ends.
        result, _ = self.run_installer("", on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in ("tumult", "tumult-net-proxyd"):
            self.assertTrue((result.home / ".cargo/bin" / name).is_file(), name)
        self.assertIn(f"Installed to {result.home}/.cargo/bin", result.stdout)
        self.assertNotIn("not on your PATH", result.stdout)

    def test_installer_ends_with_the_path_line_when_no_folder_is_on_the_path(self):
        result, _ = self.run_installer("")
        self.assertEqual(result.returncode, 0, result.stderr)
        target = result.home / ".local/bin"
        self.assertTrue((target / "tumult").is_file())
        # The last lines, not a warning that scrolls away above the build.
        hints = result.stdout.split("Tumult is ready!", 1)[1]
        self.assertIn("not on your PATH", hints)
        self.assertIn(f'export PATH="{target}:$PATH"', hints)
        self.assertIn("~/.zshrc", hints)
        self.assertLess(hints.index("export PATH"), hints.index("tumult discover"))

    def test_installer_takes_the_folder_of_tumult_install_dir(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        chosen = Path(directory.name) / "tools"
        result, _ = self.run_installer(
            "", on_path=[".cargo/bin"], env={"TUMULT_INSTALL_DIR": str(chosen)}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((chosen / "tumult").is_file())
        self.assertFalse((result.home / ".cargo/bin/tumult").exists())
        self.assertIn(f'export PATH="{chosen}:$PATH"', result.stdout)

    def test_installer_says_when_another_tumult_comes_first_on_the_path(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        other = Path(directory.name) / "tumult"
        other.write_text("#!/bin/sh\n")
        other.chmod(0o755)
        result, _ = self.run_installer(
            "", on_path=[".cargo/bin"], path_first=[directory.name]
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        hints = result.stdout.split("Tumult is ready!", 1)[1]
        self.assertIn(f"{other} comes first on your PATH", hints)

    def test_installer_starts_the_demo_stack_and_ends_with_its_addresses(self):
        result, calls = self.run_installer(
            "", on_path=[".cargo/bin"], run=run_on_a_terminal
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        # The whole stack, not only the services of Krönika.
        self.assertIn(f"{ONE_STACK} up -d\n", calls)
        # The launcher says which way it goes: this clone has no version.
        self.assertIn(
            "Building every image of the demo stack from this tree: Cargo.toml "
            "names no version.",
            result.stdout,
        )
        hints = result.stdout.split("Tumult is ready!", 1)[1]
        for address in (
            "http://localhost:8088/",
            "http://localhost:14318/",
            "http://localhost:3301/",
        ):
            with self.subTest(address=address):
                self.assertIn(address, hints)
        self.assertNotIn("http://localhost:8087/", hints)
        self.assertIn(SHOWN, hints)
        self.assertIn("Runs > New run", hints)

    def test_installer_prints_the_addresses_once_after_the_start(self):
        # Step 6 starts the stack with --start-only and prints its hints in
        # the last lines with --hints.
        result, _ = self.run_installer("", on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.count("Sign in to Krönika"), 1)
        before, after = result.stdout.split("Tumult is ready!", 1)
        self.assertIn("Demo stack started", before)
        # The password of a new demo is no secret: a pipe gets it too.
        self.assertEqual(after.count(SHOWN), 1)
        self.assertEqual(after.count(SIGNOZ_SHOWN), 1)
        self.assertNotIn("not shown", after)
        self.assertIn("Sign in to Krönika", after)

    def test_installer_leaves_the_web_ui_credentials_for_their_owner_only(self):
        result, _ = self.run_installer("", on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 0, result.stderr)
        env = result.root / ".env"
        self.assertRegex(env.read_text(), r"KRONIKA_BOOTSTRAP_TOKEN=kro_\w{20}")
        self.assertIn(f"TUMULT_MCP_DAEMON_TOKEN={MADE_TOKEN}\n", env.read_text())
        self.assertEqual(oct(env.stat().st_mode & 0o777), "0o600")

    def test_installer_skips_the_demo_when_asked(self):
        for flag in ("TUMULT_SKIP_DEMO", "TUMULT_SKIP_UI"):
            with self.subTest(flag=flag):
                result, calls = self.run_installer(
                    "", on_path=[".cargo/bin"], env={flag: "1"}
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertNotIn("docker compose", calls)
                self.assertIn(f"Skipping the demo stack ({flag}=1)", result.stdout)
                hints = result.stdout.split("Tumult is ready!", 1)[1]
                self.assertIn("make demo", hints)
                self.assertNotIn("Password:", hints)

    def test_installer_that_skips_the_demo_starts_no_container_and_needs_no_docker(
        self,
    ):
        for flag in ("TUMULT_SKIP_DEMO", "TUMULT_SKIP_UI"):
            with self.subTest(flag=flag):
                # Any call of docker fails: the install does not make one.
                result, calls = self.run_installer(
                    "docker", on_path=[".cargo/bin"], env={flag: "1"}
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertNotIn("docker ", calls)
                self.assertNotIn("make up-targets", calls)
                self.assertNotIn("make ssh-key", calls)
                hints = result.stdout.split("Tumult is ready!", 1)[1]
                self.assertNotIn("PostgreSQL:  localhost:15432", hints)
                self.assertIn(
                    "make up-targets                              # start the "
                    "Docker targets of the examples",
                    hints,
                )
        readme = " ".join((ROOT / "README.md").read_text().split())
        self.assertIn(
            "`TUMULT_SKIP_DEMO=1`: the install starts no container: no demo "
            "stack and no targets, and it needs no Docker",
            readme,
        )

    def test_a_demo_that_does_not_start_keeps_the_install(self):
        result, _ = self.run_installer(
            "", on_path=[".cargo/bin"], env={"MOCK_DOCKER_FAILS": "kronika.yml"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("The demo stack did not start", result.stdout)
        hints = result.stdout.split("Tumult is ready!", 1)[1]
        self.assertIn("make demo", hints)
        self.assertNotIn("Password:", hints)
        self.assertTrue((result.home / ".cargo/bin/tumult").is_file())

    def test_failed_build_never_installs_or_verifies_stale_binary(self):
        result, calls = self.run_installer("cargo")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("cp ", calls)
        self.assertNotIn("stale-binary-executed", calls)

    def test_failed_target_start_never_claims_readiness(self):
        result, calls = self.run_installer("make")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("Docker targets started", result.stdout)
        self.assertNotIn("stale-binary-executed", calls)

    def test_installer_hints_name_the_clone_and_only_lab_examples(self):
        result, _ = self.run_installer("")
        self.assertEqual(result.returncode, 0, result.stderr)
        hints = result.stdout.split("Your first run:", 1)[1]
        self.assertIn("  cd ", hints)
        self.assertNotIn("postgres-failover", hints)
        self.assertIn("https://tumult.rs", hints)
        self.assertNotIn("github.io", hints)


# What the caller's shell may hold that would change a run of the launcher.
# The setting of .env that moves each host port of the stack, and the port
# it has when .env does not set it, by service and port in the container.
PORT_SETTINGS = {
    ("demo-postgres", 5432): ("DEMO_POSTGRES_PORT", 5433),
    ("demo-app", 8080): ("DEMO_APP_PORT", 8080),
    ("demo-sshd", 22): ("DEMO_SSH_PORT", 2222),
    ("signoz", 8080): ("SIGNOZ_PORT", 3301),
    ("dynatrace-stand-in", 8080): ("DYNATRACE_STAND_IN_PORT", 3302),
    ("incident-stand-ins", 8080): ("INCIDENT_STAND_INS_PORT", 3303),
    ("tumult-collector", 8888): ("COLLECTOR_METRICS_PORT", 18888),
    ("tumult-mcp", 3100): ("TUMULT_MCP_PORT", 3100),
    ("tumultd", 4317): ("KRONIKA_HOST_GRPC_PORT", 14317),
    ("tumultd", 4318): ("KRONIKA_HOST_HTTP_PORT", 14318),
    ("labs", 8000): ("LABS_PORT", 8088),
}
CALLER_SETTINGS = (
    "DEMO_PASSWORD",
    "TUMULT_ENVIRONMENT",
    "KRONIKA_DEMO_SIGN_IN",
    "SIGNOZ",
    "SIGNOZ_EMAIL",
    "SIGNOZ_PASSWORD",
    "COMPOSE_PROFILES",
    "TUMULT_MCP_DAEMON_TOKEN",
    *(setting for setting, _ in PORT_SETTINGS.values()),
    "KRONIKA_IMAGE",
    "TUMULT_BUILD",
    "MAKEFLAGS",
)
# git reads no config of the machine, and no repository of a git hook.
GIT_ENV = {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}


def caller_env():
    """The environment of the caller without its settings of the launcher
    and of git."""
    return {
        key: value
        for key, value in os.environ.items()
        if key not in CALLER_SETTINGS and not key.startswith("GIT_")
    }


def git(repo, *args):
    """Run git in the repository `repo`, as a user of its own."""
    subprocess.run(
        ["git", "-C", str(repo), "-c", "user.name=Test", "-c", "user.email=t@t.test"]
        + list(args),
        env={**caller_env(), **GIT_ENV},
        capture_output=True,
        text=True,
        check=True,
        timeout=30,
    )


# The version of a stand-in release, its images and the names the compose
# files give them.
RELEASE = "9.9.9"
RELEASE_PULLS = "".join(
    f"docker pull ghcr.io/mwigge/{name}:{RELEASE}\n"
    for name in ("tumult", "tumultd", "tumult-mcp")
)
RELEASE_TAGS = (
    f"docker tag ghcr.io/mwigge/tumult:{RELEASE} tumult\n"
    f"docker tag ghcr.io/mwigge/tumultd:{RELEASE} tumult-kronika:latest\n"
    f"docker tag ghcr.io/mwigge/tumult-mcp:{RELEASE} tumult-mcp:demo\n"
)


def release_clone(repo, tag=f"v{RELEASE}"):
    """Make the checkout `repo` a clone at the tag `tag`, with the version
    RELEASE in its Cargo.toml and .env ignored, as the clone of a release."""
    (repo / "Cargo.toml").write_text(
        '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "'
        + RELEASE
        + '"\nedition = "2021"\n'
    )
    (repo / ".gitignore").write_text(".env*\n!.env.example\n")
    git(repo, "init", "-q")
    git(repo, "add", ".")
    git(repo, "commit", "-q", "-m", "release")
    git(repo, "tag", tag)


def run_demo_up(
    env_text=None,
    args=(),
    env=None,
    env_mode=None,
    stale_tmp=False,
    tree=None,
    run=run_on_a_pipe,
):
    """Run scripts/demo-up.sh in a copy of the repository with the stand-in
    docker. `env` adds to the environment of the run: a setting such as
    SIGNOZ, or what the stand-in answers (see STUB_DOCKER). Returns the
    result, the .env text and the calls.

    `env_mode` is the mode of the .env that `env_text` writes. `stale_tmp`
    leaves an .env.tmp that everyone can read, as a run that stopped
    halfway does. The result also carries the mode of .env at the end
    (`env_mode`), the mode of each file that mv moved (`moved`), the
    environment of each compose call (`compose_env`), each request to
    tumultd with its token (`asked`), each key to read SigNoz that went into
    the volume of Krönika (`keys`) and the folder of the copy (`repo`).
    `tree` makes more of the copy before the run, such as release_clone.
    `run` gives the script its output: a pipe, or a terminal."""
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        repo = root / "repo"
        stub = root / "bin"
        stub_checkout(repo, stub)
        if tree is not None:
            tree(repo)
        if env_text is not None:
            (repo / ".env").write_text(env_text)
        if env_mode is not None:
            (repo / ".env").chmod(env_mode)
        if stale_tmp:
            (repo / ".env.tmp").write_text("KRONIKA_INGEST_TOKEN=\n")
            (repo / ".env.tmp").chmod(0o644)
        # mv logs the mode of the file it moves, and then moves it.
        mv = stub / "mv"
        mv.write_text(
            '#!/bin/sh\nls -l "$1" | cut -c1-10 >> "$STUB_MOVES"\nexec /bin/mv "$@"\n'
        )
        mv.chmod(0o755)
        logs = {
            name: root / f"{name}.log"
            for name in ("calls", "moves", "env", "auth", "keys")
        }
        for path in logs.values():
            path.write_text("")
        # The usual umask: a file that the script makes without care is
        # readable by everyone.
        result = run(
            ["sh", str(repo / "scripts/demo-up.sh"), *args],
            cwd=root,
            env={
                **caller_env(),
                **GIT_ENV,
                "PATH": f"{stub}:{os.environ['PATH']}",
                "STUB_LOG": str(logs["calls"]),
                "STUB_MOVES": str(logs["moves"]),
                "STUB_ENV_LOG": str(logs["env"]),
                "STUB_AUTH_LOG": str(logs["auth"]),
                "STUB_KEY_LOG": str(logs["keys"]),
                **(env or {}),
            },
            timeout=20,
            umask=0o022,
        )
        dotenv = repo / ".env"
        result.env_mode = dotenv.stat().st_mode & 0o777 if dotenv.exists() else None
        result.moved = logs["moves"].read_text().split()
        result.compose_env = logs["env"].read_text().splitlines()
        result.asked = logs["auth"].read_text().splitlines()
        result.keys = logs["keys"].read_text().split()
        result.repo = repo
        text = dotenv.read_text() if dotenv.exists() else ""
        return result, text, logs["calls"].read_text()


def env_value(text, key):
    """The last value of `key` in the text of an .env, or None."""
    found = re.findall(rf"^{key}=(.*)$", text, re.M)
    return found[-1] if found else None


# The services of SigNoz, which SIGNOZ=0 leaves out.
SIGNOZ_SERVICES = ("signoz", "signoz-clickhouse", "signoz-ingester")
WITHOUT_SIGNOZ = "".join(f" --scale {name}=0" for name in SIGNOZ_SERVICES)
# The volumes of the SigNoz of Tumult 3.1.3 and before.
OLD_SIGNOZ = "tumult-demo_signoz-clickhouse-data tumult-demo_signoz-data"
MIB = 1 << 20
GIB = 1 << 30


def default_limits():
    """The memory limits in MiB of every service that starts by default."""
    return sum(mib for mib, profiled in stack_limits().values() if not profiled)


def signoz_limits():
    """The memory limits in MiB of the services of SigNoz."""
    return sum(stack_limits()[name][0] for name in SIGNOZ_SERVICES)


# An .env with the two tokens of Krönika set.
BOOTSTRAP = "kro_my_own_token_0123456789"
SET_ENV = (
    f"KRONIKA_BOOTSTRAP_TOKEN={BOOTSTRAP}\n"
    "KRONIKA_INGEST_TOKEN=kro_my_ingest_token_0123456789\n"
)
# The keys the .env of an older demo has for the passwords of its
# people. The demo reads none of them any more.
OLD_KEYS = {
    "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD": "admin-of-the-old-demo",
    "LAB_LEARNER_PASSWORD": "learner-of-the-old-demo",
    "LAB_REVIEWER_PASSWORD": "reviewer-of-the-old-demo",
    "DEMO_SECOND_ADMIN_PASSWORD": "second-of-the-old-demo",
}
OLD_ENV = SET_ENV + "".join(f"{key}={value}\n" for key, value in OLD_KEYS.items())
# The people of that demo, in Krönika with those passwords.
OLD_PEOPLE = {
    "admin": OLD_KEYS["KRONIKA_BOOTSTRAP_ADMIN_PASSWORD"],
    "learner": OLD_KEYS["LAB_LEARNER_PASSWORD"],
    "reviewer": OLD_KEYS["LAB_REVIEWER_PASSWORD"],
    "second-admin": OLD_KEYS["DEMO_SECOND_ADMIN_PASSWORD"],
    "bob": "bob-of-the-old-demo",
}
# The volume with the data of Krönika, as Docker names it.
DATA = "tumult-demo_tumult-kronika-data"
# What GET /api/me says of a token of admin, and of an operator token that
# is scoped to one environment.
ME_ADMIN = (
    '{"auth_required":true,"authenticated":true,"env_scopes":[],'
    '"must_change":false,"role":"admin","username":"admin"}'
)
ME_SCOPED = (
    '{"auth_required":true,"authenticated":true,"env_scopes":["lab"],'
    '"must_change":true,"role":"operator","username":"demo-mcp"}'
)
BUILD_BASE = "docker build -f docker/Dockerfile.tumult -t tumult .\n"
UP = f"{ONE_STACK} up -d\n"
UP_MCP = f"{ONE_STACK} up -d --no-deps tumult-mcp\n"
ASK = " exec -T tumultd curl "


class DemoLauncherTests(unittest.TestCase):
    """scripts/demo-up.sh: the one start script of the stack."""

    def at(self, calls, line, last=False):
        """Where `line` is in the calls; the test fails when it is not."""
        self.assertIn(line, calls)
        return calls.rindex(line) if last else calls.index(line)

    def test_the_launcher_is_demo_up_and_no_file_names_the_old_one(self):
        self.assertTrue(LAUNCHER.is_file())
        self.assertFalse((ROOT / "scripts/ui-up.sh").exists())
        # The release notes and the changelog record the past.
        found = subprocess.run(
            ["git", "-C", str(ROOT), "grep", "--untracked", "-l", "-F", "ui-up.sh"]
            + ["--", ".", ":!CHANGELOG.md", ":!docs/releases"]
            + [":!scripts/test-distribution.py"],
            capture_output=True,
            text=True,
            timeout=30,
        )
        self.assertEqual(found.stdout, "")

    def test_it_writes_values_that_keep_the_rules_of_the_daemon(self):
        result, env, calls = run_demo_up()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(env_value(env, "KRONIKA_BOOTSTRAP_TOKEN"), r"^kro_.{20,}$")
        self.assertTrue(env_value(env, "KRONIKA_INGEST_TOKEN"))
        # One line per key: the empty lines of .env.example are filled.
        self.assertEqual(len(re.findall(r"^KRONIKA_INGEST_TOKEN=", env, re.M)), 1)
        # The base image of tumult-mcp first, then the images of the stack,
        # then the start of all of it.
        base = self.at(calls, BUILD_BASE)
        build = self.at(calls, f"{ONE_STACK} build\n")
        self.assertLess(base, build)
        self.assertLess(build, self.at(calls, UP))
        self.assertIn("http://localhost:14318/", result.stdout)
        self.assertIn("Runs > New run", result.stdout)

    def test_a_terminal_shows_the_password_of_signoz_and_a_log_names_where_it_is(self):
        # The output of a start is often kept: in a log of CI, in a file, in
        # a ticket.
        password = "My-signoz-password-1"
        mine = f"{SET_ENV}SIGNOZ_EMAIL=me@example.test\nSIGNOZ_PASSWORD={password}\n"
        shown, _, _ = run_demo_up(mine, ["--hints"], run=run_on_a_terminal)
        logged, _, _ = run_demo_up(mine, ["--hints"])
        self.assertEqual(shown.returncode, 0, shown.stderr)
        self.assertEqual(logged.returncode, 0, logged.stderr)
        self.assertIn(f"  Password:  {password}\n", shown.stdout)
        self.assertNotIn("not shown", shown.stdout)
        self.assertNotIn(password, logged.stdout + logged.stderr)
        self.assertEqual(logged.stdout.count(NOT_SHOWN), 1)
        for result in (shown, logged):
            self.assertIn("  User:      me@example.test\n", result.stdout)
            self.assertIn(
                f"  It is SIGNOZ_PASSWORD in {result.repo}/.env.\n", result.stdout
            )

    def test_it_moves_to_other_ports_when_a_collector_holds_14318(self):
        # The collector answers "404 page not found" where the UI should be.
        result, env, _ = run_demo_up(env={"STUB_PS": "tumult-collector docker"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env_value(env, "KRONIKA_HOST_HTTP_PORT"), "24318")
        self.assertEqual(env_value(env, "KRONIKA_HOST_GRPC_PORT"), "24317")
        self.assertIn("http://localhost:24318/", result.stdout)
        self.assertNotIn("http://localhost:14318/", result.stdout)

    def test_it_keeps_14318_when_the_stack_itself_holds_it(self):
        result, env, _ = run_demo_up(
            env={"STUB_PS": "tumult-kronika-tumultd tumult-demo"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIsNone(env_value(env, "KRONIKA_HOST_HTTP_PORT"))
        self.assertIn("http://localhost:14318/", result.stdout)

    def test_reset_deletes_all_the_data_and_keeps_the_values_of_env(self):
        result, env, calls = run_demo_up(SET_ENV, args=["--reset"])
        self.assertEqual(result.returncode, 0, result.stderr)
        # Every volume of the project, the ones of the profiles too.
        down = self.at(
            calls,
            f"{ONE_STACK} --profile forecast --profile dynatrace-stand-in --profile incident-stand-ins down -v"
            " --remove-orphans\n",
        )
        self.assertLess(down, self.at(calls, BUILD_BASE))
        self.assertLess(down, self.at(calls, UP))
        self.assertEqual(env_value(env, "KRONIKA_BOOTSTRAP_TOKEN"), BOOTSTRAP)
        self.assertIn(SHOWN, result.stdout)

    def test_check_deletes_all_the_data_and_starts_the_stack_without_the_warm_up(self):
        # make demo-check starts the stack this way and runs the sweep
        # itself: a warm-up from here would run demo-check.sh inside itself.
        result, env, calls = run_demo_up(SET_ENV, args=["--check"])
        self.assertEqual(result.returncode, 0, result.stderr)
        down = self.at(
            calls,
            f"{ONE_STACK} --profile forecast --profile dynatrace-stand-in --profile incident-stand-ins down -v"
            " --remove-orphans\n",
        )
        self.assertLess(down, self.at(calls, BUILD_BASE))
        self.assertLess(self.at(calls, BUILD_BASE), self.at(calls, UP))
        # tumult-mcp gets its operator token, so the runs of the check land
        # in Krönika.
        self.assertEqual(env_value(env, "TUMULT_MCP_DAEMON_TOKEN"), MADE_TOKEN)
        self.assertLess(self.at(calls, UP), self.at(calls, UP_MCP))
        self.assertNotIn("demo-check", calls)
        self.assertNotIn("import-dashboards", calls)
        self.assertNotIn("Password:", result.stdout)

    def test_a_clean_start_names_every_profile_of_the_stack(self):
        # A service of a profile that the down does not name keeps its
        # container and its data.
        profiles = stack_profiles()
        self.assertTrue(profiles)
        for mode in ("--reset", "--check"):
            with self.subTest(mode=mode):
                result, _, calls = run_demo_up(SET_ENV, args=[mode])
                self.assertEqual(result.returncode, 0, result.stderr)
                down = [line for line in calls.splitlines() if " down " in line]
                self.assertEqual(len(down), 1, down)
                named = sorted(re.findall(r"--profile (\S+)", down[0]))
                self.assertEqual(named, profiles)
                self.assertTrue(down[0].endswith(" down -v --remove-orphans"), down)

    def test_start_only_starts_the_stack_and_prints_no_hints(self):
        # install.sh prints the hints itself, in its last lines.
        result, _, calls = run_demo_up(SET_ENV, args=["--start-only"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)
        self.assertNotIn("Password:", result.stdout)

    def test_hints_print_every_address_and_change_nothing(self):
        result, env, calls = run_demo_up(SET_ENV + "SIGNOZ=1\n", args=["--hints"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env, SET_ENV + "SIGNOZ=1\n")
        # They ask Krönika who signs in, and call Docker for nothing else.
        for call in calls.splitlines():
            self.assertIn(ASK, call)
        for address in (
            "http://localhost:14318/",
            "http://localhost:8088/",
            "http://localhost:3301/",
            "http://localhost:8080/orders",
            "http://localhost:3100/mcp",
        ):
            with self.subTest(address=address):
                self.assertIn(address, result.stdout)
        # The labs shell starts a new learner on the tour, which took the
        # place of the control panel of the demo.
        self.assertRegex(
            result.stdout,
            r"\n  Learn labs, the tour first \.+ http://localhost:8088/\n",
        )
        self.assertNotIn("8087", result.stdout)
        self.assertNotIn("control panel", result.stdout.lower())
        self.assertIn(
            "In the learn labs: take the tour first. Its first lesson asks for a "
            "run, as an\nAI agent does. You approve it in Krönika, as admin.",
            result.stdout,
        )
        self.assertIn(SHOWN, result.stdout)
        for command in ("make demo-stop", "make demo-reset", "make demo-down"):
            with self.subTest(command=command):
                self.assertIn(command, result.stdout)
        # A lab that still looks broken starts again on its own.
        self.assertIn(
            "\nLab:     make lab-reset LAB=chaos   (starts one lab again, keeps "
            "Krönika)\n",
            result.stdout,
        )

    def test_hints_end_with_the_labs_shell_and_the_one_first_step(self):
        # The last lines a new user sees name one thing to do first.
        result, _, _ = run_demo_up(SET_ENV, args=["--hints"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(
            result.stdout.endswith(
                "\nStart here: open http://localhost:8088/ and select Take the tour.\n"
                "  It asks for your first run. You approve it in Krönika.\n"
                "  Your first hour, step by step: "
                "https://tumult.rs/get-started/first-hour.html\n"
            ),
            result.stdout[-500:],
        )

    def test_an_unknown_mode_stops_with_the_usage(self):
        result, _, calls = run_demo_up(args=["--nope"])
        self.assertEqual(result.returncode, 2)
        self.assertIn("Usage:", result.stderr)
        self.assertEqual(calls, "")

    def test_a_plain_start_deletes_nothing_and_names_the_reset(self):
        result, _, calls = run_demo_up()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("volume rm", calls)
        self.assertNotIn(" down", calls)
        self.assertIn("make demo-reset", result.stdout)

    def test_it_makes_an_operator_token_for_mcp_once_the_daemon_answers(self):
        result, env, calls = run_demo_up(SET_ENV, args=["--start-only"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env_value(env, "TUMULT_MCP_DAEMON_TOKEN"), MADE_TOKEN)
        # Admin asks, with the bootstrap token, once tumultd answers.
        self.assertEqual(
            result.asked,
            [
                f"GET /healthz {BOOTSTRAP}",
                f"POST /api/users {BOOTSTRAP}",
                f"POST /api/tokens {BOOTSTRAP}",
            ],
        )
        self.assertLess(self.at(calls, UP), self.at(calls, ASK))
        user = next(line for line in calls.splitlines() if "/api/users" in line)
        self.assertIn('{"username":"demo-mcp","role":"operator"}', user)
        token = next(line for line in calls.splitlines() if "/api/tokens" in line)
        self.assertIn('{"name":"demo-mcp","user_id":"u-new"}', token)
        # tumult-mcp starts again, so it reads the new token of .env.
        self.assertLess(self.at(calls, ASK, last=True), self.at(calls, UP_MCP))
        self.assertIn("Made an operator token for tumult-mcp", result.stdout)

    def test_no_secret_is_in_the_arguments_of_a_command(self):
        # The process list of the machine shows the arguments of a command.
        result, env, calls = run_demo_up(SET_ENV + "DEMO_PASSWORD=my-own-password\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("POST /api/auth/login admin", result.asked)
        for key in (
            "DEMO_PASSWORD",
            "KRONIKA_BOOTSTRAP_TOKEN",
            "KRONIKA_INGEST_TOKEN",
            "TUMULT_MCP_DAEMON_TOKEN",
        ):
            with self.subTest(key=key):
                self.assertNotIn(env_value(env, key), calls)

    def test_a_valid_operator_token_of_env_is_kept(self):
        mine = "kro_mine_operator_0123456789abcdef"
        result, env, calls = run_demo_up(
            SET_ENV + f"TUMULT_MCP_DAEMON_TOKEN={mine}\n",
            args=["--start-only"],
            env={"STUB_VALID_TOKEN": mine},
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env_value(env, "TUMULT_MCP_DAEMON_TOKEN"), mine)
        self.assertEqual(
            result.asked, [f"GET /healthz {BOOTSTRAP}", f"GET /api/me {mine}"]
        )
        self.assertNotIn(UP_MCP, calls)

    def test_a_token_the_daemon_does_not_know_is_replaced(self):
        # As after make demo-down: the store that knew it is gone.
        stale = "kro_stale_token_0123456789abcdef"
        result, env, calls = run_demo_up(SET_ENV + f"TUMULT_MCP_DAEMON_TOKEN={stale}\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"GET /api/me {stale}", result.asked)
        self.assertEqual(env_value(env, "TUMULT_MCP_DAEMON_TOKEN"), MADE_TOKEN)
        self.assertIn(UP_MCP, calls)

    def test_a_token_of_another_role_or_with_an_environment_scope_is_replaced(self):
        # The daemon refuses a journal sent with a scoped token, and admin's
        # bootstrap token is not the token of tumult-mcp.
        mine = "kro_mine_other_0123456789abcdef"
        for me in (ME_ADMIN, ME_SCOPED):
            with self.subTest(me=me):
                result, env, _ = run_demo_up(
                    SET_ENV + f"TUMULT_MCP_DAEMON_TOKEN={mine}\n",
                    env={"STUB_VALID_TOKEN": mine, "STUB_ME": me},
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(env_value(env, "TUMULT_MCP_DAEMON_TOKEN"), MADE_TOKEN)

    def test_the_user_of_mcp_of_an_earlier_start_gets_a_new_token(self):
        result, env, _ = run_demo_up(
            SET_ENV, args=["--start-only"], env={"STUB_USER_EXISTS": "1"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            env_value(env, "TUMULT_MCP_DAEMON_TOKEN"),
            "kro_made_for_u-old_0123456789abcdef",
        )
        self.assertEqual(
            result.asked,
            [
                f"GET /healthz {BOOTSTRAP}",
                f"POST /api/users {BOOTSTRAP}",
                f"GET /api/users {BOOTSTRAP}",
                f"POST /api/tokens {BOOTSTRAP}",
            ],
        )

    def test_a_daemon_that_never_answers_stops_the_start(self):
        result, env, calls = run_demo_up(SET_ENV, env={"STUB_DAEMON_DOWN": "1"})
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Krönika did not start in", result.stderr)
        self.assertIn("logs tumultd", result.stderr)
        self.assertNotRegex(env, r"(?m)^TUMULT_MCP_DAEMON_TOKEN=.")
        self.assertNotIn("demo-check", calls)
        self.assertNotIn("Password:", result.stdout)

    def test_a_token_of_the_shell_of_the_caller_never_reaches_the_stack(self):
        shell = "kro_of_the_shell_0123456789abcdef"
        result, env, _ = run_demo_up(SET_ENV, env={"TUMULT_MCP_DAEMON_TOKEN": shell})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(result.compose_env)
        for line in result.compose_env:
            with self.subTest(call=line):
                self.assertNotIn(shell, line)
        self.assertEqual(env_value(env, "TUMULT_MCP_DAEMON_TOKEN"), MADE_TOKEN)

    def test_a_start_writes_no_shared_token_of_tumult_mcp(self):
        # A shared token only reads. lab-setup makes the token of the tour,
        # and make mcp-token one for the agent of the user.
        result, env, calls = run_demo_up(SET_ENV)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)
        self.assertNotIn("TUMULT_MCP_TOKEN", env)
        self.assertNotIn("TUMULT_MCP_TOKEN", result.stdout)
        self.assertIn("a token for your own AI agent: make mcp-token\n", result.stdout)

    def test_a_docker_without_buildx_stops_the_start_and_says_what_to_install(self):
        result, _, calls = run_demo_up(SET_ENV, env={"MOCK_DOCKER_FAILS": "buildx"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "Your Docker has no Buildx, and the demo needs it to build its images. "
            "Install the Buildx plugin (Docker Desktop has it), and check it with: "
            "docker buildx version. Then run make demo again.",
            result.stderr,
        )
        # The check comes before any build or start.
        self.assertEqual(calls, "docker info\ndocker buildx version\n")

    def test_a_start_runs_the_fault_sweep_once_and_imports_the_dashboards(self):
        result, _, calls = run_demo_up(SET_ENV)
        self.assertEqual(result.returncode, 0, result.stderr)
        # After tumult-mcp has its token, so the runs land in Krönika.
        sweep = self.at(calls, "demo-check --mode populate SIGNOZ=1\n")
        self.assertLess(self.at(calls, UP_MCP), sweep)
        dashboards = self.at(
            calls, "import-dashboards http://localhost:3301 SIGNOZ=1\n"
        )
        self.assertLess(sweep, dashboards)

    def test_a_start_gives_kronika_a_key_to_read_signoz_and_shows_it_nowhere(self):
        for args in ((), ("--check",)):
            with self.subTest(args=args):
                result, env, calls = run_demo_up(SET_ENV, args)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.keys, ["NEW-KEY"])
                asked = "read-key http://localhost:3301 admin@tumult.local\n"
                self.assertLess(self.at(calls, UP), self.at(calls, asked))
                self.assertIn("Krönika got a key to read SigNoz", result.stdout)
                for text in (result.stdout, result.stderr, env, calls):
                    self.assertNotIn("NEW-KEY", text)

    def test_a_key_that_signoz_takes_is_kept_and_another_one_is_replaced(self):
        result, _, calls = run_demo_up(SET_ENV, env={"STUB_KEY": "GOOD-KEY"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.keys, [])
        self.assertNotIn("read-key", calls)
        # SigNoz started new, so it does not know the key of before.
        result, _, _ = run_demo_up(SET_ENV, env={"STUB_KEY": "OLD-KEY"})
        self.assertEqual(result.keys, ["NEW-KEY"])

    def test_a_demo_whose_signoz_gives_no_key_starts_and_says_why(self):
        result, _, _ = run_demo_up(SET_ENV, env={"STUB_NO_KEY": "1"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.keys, [])
        self.assertIn("it has no role", result.stderr)
        self.assertIn("Krönika does not read SigNoz yet", result.stderr)
        self.assertIn("The Tumult demo is up", result.stdout)

    def test_signoz_0_leaves_signoz_out_and_is_kept_in_env(self):
        result, env, calls = run_demo_up(SET_ENV, env={"SIGNOZ": "0"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"{ONE_STACK} up -d{WITHOUT_SIGNOZ}\n", calls)
        self.assertNotIn(UP, calls)
        self.assertEqual(env_value(env, "SIGNOZ"), "0")
        # The collector reads signoz-0.yaml.
        up = next(line for line in result.compose_env if " up -d --scale" in line)
        self.assertIn(" SIGNOZ=0 ", up)
        self.assertIn("demo-check --mode populate SIGNOZ=0\n", calls)
        self.assertNotIn("import-dashboards", calls)
        self.assertNotIn("read-key", calls)
        self.assertEqual(result.keys, [])
        self.assertNotIn("http://localhost:3301/", result.stdout)
        self.assertNotIn("Sign in to SigNoz", result.stdout)
        self.assertIn("SIGNOZ=1 make demo", result.stdout)

    def test_every_new_demo_has_the_one_known_password_of_signoz(self):
        # The .env of a new demo names it, and compose takes the same one for
        # an older .env that names none.
        _, env, _ = run_demo_up()
        signoz = stack_services()["signoz"]
        for key, known in (
            ("SIGNOZ_EMAIL", "admin@tumult.local"),
            ("SIGNOZ_PASSWORD", "Tumult-local-1"),
        ):
            with self.subTest(key=key):
                self.assertEqual(env_value(env, key), known)
                self.assertIn(f"${{{key}:-{known}}}", signoz)
        older, kept, _ = run_demo_up(SET_ENV)
        self.assertEqual(older.returncode, 0, older.stderr)
        self.assertIn(SIGNOZ_SHOWN, older.stdout)
        self.assertNotIn("SIGNOZ_PASSWORD", kept)

    def test_an_older_env_keeps_the_password_that_was_made_for_signoz(self):
        made = "Sz1-0123456789abcdef0123456789abcdef"
        text = f"{SET_ENV}SIGNOZ_EMAIL=me@example.test\nSIGNOZ_PASSWORD={made}\n"
        for run in (run_on_a_terminal, run_on_a_pipe):
            with self.subTest(run=run.__name__):
                result, env, _ = run_demo_up(text, run=run)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(env_value(env, "SIGNOZ_PASSWORD"), made)
                self.assertEqual(env_value(env, "SIGNOZ_EMAIL"), "me@example.test")
                self.assertNotIn("Tumult-local-1", result.stdout)

    def test_the_hints_show_the_password_that_signoz_takes_from_the_shell(self):
        # Compose takes the one of the shell before the one of .env.
        result, _, _ = run_demo_up(
            SET_ENV + "SIGNOZ_PASSWORD=Of-the-env-file-1\n",
            ["--hints"],
            env={"SIGNOZ_PASSWORD": "Of-the-shell-1"},
            run=run_on_a_terminal,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("  Password:  Of-the-shell-1\n", result.stdout)
        self.assertIn("  It is SIGNOZ_PASSWORD of your shell.\n", result.stdout)
        self.assertNotIn("Of-the-env-file-1", result.stdout)

    def test_each_page_that_opens_signoz_says_how_to_sign_in(self):
        for name in (
            "README.md",
            "Makefile",
            "start.sh",
            "demo/README.md",
            "docker/README.md",
            "docker/signoz/README.md",
            "docs/get-started/other-ways-to-run.md",
            "docs/guides/observability-setup.md",
            "docs/security-assessment.md",
        ):
            with self.subTest(page=name):
                text = (ROOT / name).read_text()
                self.assertIn("admin@tumult.local", text)
                self.assertIn("Tumult-local-1", text)

    def test_a_password_that_signoz_refuses_stops_the_start_before_anything(self):
        for weak in (
            "Short-1",
            "no-upper-case-1",
            "NO-LOWER-CASE-1",
            "No-digit-in-here",
            "NoSignInHere123",
        ):
            with self.subTest(password=weak):
                text = SET_ENV + f"SIGNOZ_PASSWORD={weak}\n"
                result, _, calls = run_demo_up(text)
                self.assertEqual(result.returncode, 2)
                self.assertIn("SIGNOZ_PASSWORD", result.stderr)
                self.assertIn("12 characters", result.stderr)
                self.assertNotIn(weak, result.stdout + result.stderr)
                self.assertNotIn("docker compose", calls)
        # Without SigNoz nothing reads it.
        result, _, _ = run_demo_up(
            SET_ENV + "SIGNOZ_PASSWORD=short\n", env={"SIGNOZ": "0"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_an_upgrade_says_that_signoz_starts_new_and_keeps_its_old_volumes(self):
        old = {"STUB_OLD_VOLUMES": OLD_SIGNOZ.replace(" ", "\n")}
        result, _, calls = run_demo_up(SET_ENV, env=old)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("start new", result.stdout)
        self.assertIn(f"docker volume rm {OLD_SIGNOZ}\n", result.stdout)
        self.assertNotIn("volume rm", calls)
        # A new stack has nothing to say, and neither has one without SigNoz.
        for env in ({}, {**old, "SIGNOZ": "0"}):
            with self.subTest(env=env):
                result, _, _ = run_demo_up(SET_ENV, env=env)
                self.assertNotIn("start new", result.stdout)

    def test_a_reset_deletes_the_old_volumes_of_signoz_too(self):
        volumes = "\n".join([*OLD_SIGNOZ.split(), "other_signoz-data"])
        for mode in ("--reset", "--check"):
            with self.subTest(mode=mode):
                result, _, calls = run_demo_up(
                    SET_ENV, args=[mode], env={"STUB_OLD_VOLUMES": volumes}
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                removed = re.findall(r"^docker volume rm (.+)$", calls, re.M)
                self.assertEqual(removed, OLD_SIGNOZ.split())
                self.assertLess(
                    self.at(calls, " down -v "), self.at(calls, "docker volume rm ")
                )

    def test_signoz_0_of_the_env_file_works_without_the_command_line(self):
        result, env, calls = run_demo_up(SET_ENV + "SIGNOZ=0\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"{ONE_STACK} up -d{WITHOUT_SIGNOZ}\n", calls)
        self.assertEqual(env_value(env, "SIGNOZ"), "0")

    def test_signoz_of_the_command_line_wins_over_the_env_file(self):
        result, env, calls = run_demo_up(SET_ENV + "SIGNOZ=0\n", env={"SIGNOZ": "1"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)
        self.assertEqual(env_value(env, "SIGNOZ"), "1")

    def test_a_start_keeps_signoz_and_the_profiles_in_env(self):
        result, env, _ = run_demo_up(SET_ENV)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env_value(env, "SIGNOZ"), "1")
        self.assertEqual(env_value(env, "COMPOSE_PROFILES"), "")
        result, env, _ = run_demo_up(SET_ENV, env={"COMPOSE_PROFILES": "forecast"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env_value(env, "COMPOSE_PROFILES"), "forecast")

    def test_the_profiles_of_the_env_file_reach_every_compose_call(self):
        result, _, _ = run_demo_up(SET_ENV + "COMPOSE_PROFILES=forecast\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(result.compose_env)
        for line in result.compose_env:
            with self.subTest(call=line):
                self.assertIn(" COMPOSE_PROFILES=forecast ", line)

    def removals(self, calls):
        """The calls that take something away, in their order."""
        words = (" rm ", " down", " stop ", " kill ", " prune")
        return [
            line for line in calls.splitlines() if any(word in line for word in words)
        ]

    def test_a_profile_that_is_no_longer_chosen_loses_its_container_and_no_data(self):
        off = {
            "forecast": "forecastd",
            "dynatrace-stand-in": "dynatrace-stand-in",
            "incident-stand-ins": "incident-stand-ins",
        }
        there = " ".join(["tumultd", "signoz", *off.values()])
        for chosen in ("", "forecast", "dynatrace-stand-in", ",".join(off)):
            with self.subTest(chosen=chosen):
                result, env, calls = run_demo_up(
                    SET_ENV + f"COMPOSE_PROFILES={','.join(off)}\n",
                    env={"COMPOSE_PROFILES": chosen, "STUB_THERE": there},
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                gone = [
                    (profile, service)
                    for profile, service in off.items()
                    if profile not in chosen.split(",")
                ]
                # One service by its name each, with no -v: its volumes stay.
                self.assertEqual(
                    self.removals(calls),
                    [
                        f"{ONE_STACK} --profile {profile} rm --stop --force {service}"
                        for profile, service in gone
                    ],
                )
                for profile, service in off.items():
                    said = f"Taking {service} away: the profile {profile} is off now. Its data stays."
                    check = (
                        self.assertIn
                        if (profile, service) in gone
                        else self.assertNotIn
                    )
                    check(said, result.stdout)
                for line in self.removals(calls):
                    self.assertLess(self.at(calls, line), self.at(calls, UP))
                self.assertEqual(env_value(env, "COMPOSE_PROFILES"), chosen)

    def test_a_plain_start_keeps_the_profiles_of_env_and_takes_nothing_away(self):
        kept = SET_ENV + "COMPOSE_PROFILES=dynatrace-stand-in\n"
        result, env, calls = run_demo_up(kept, env={"STUB_THERE": "dynatrace-stand-in"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.removals(calls), [])
        self.assertEqual(env_value(env, "COMPOSE_PROFILES"), "dynatrace-stand-in")
        # With no profile and no container of one, there is nothing to say.
        result, _, calls = run_demo_up(SET_ENV, env={"STUB_THERE": "tumultd"})
        self.assertEqual(self.removals(calls), [])
        self.assertNotIn("is off now", result.stdout)

    def test_the_launcher_knows_the_service_of_each_profile_of_the_stack(self):
        listed = re.search(r'(?m)^PROFILE_SERVICES="([^"]+)"$', LAUNCHER.read_text())
        self.assertIsNotNone(listed, "PROFILE_SERVICES is not in the launcher")
        named = {
            f"{profile}:{name}"
            for profile in stack_profiles()
            for name, block in stack_services().items()
            if f'    profiles: ["{profile}"]' in block
        }
        self.assertEqual(set(listed[1].split()), named)

    def test_a_setting_that_is_not_valid_stops_it_before_docker_starts_anything(self):
        for name, value in (("SIGNOZ", "no"), ("COMPOSE_PROFILES", "forecast;rm")):
            with self.subTest(name=name):
                result, _, calls = run_demo_up(SET_ENV, env={name: value})
                self.assertEqual(result.returncode, 2)
                self.assertIn(name, result.stderr)
                self.assertNotIn("docker compose", calls)
                self.assertNotIn("docker build ", calls)

    def test_it_stops_an_old_kronika_project_and_keeps_its_data(self):
        # make demo-check starts the stack with --check, so that mode stops
        # it too. Its data is not the data of this stack.
        volumes = "tumult-kronika_tumult-kronika-data"
        old = {"STUB_OLD": "c0ffee", "STUB_OLD_VOLUMES": volumes}
        for args in ((), ("--check",)):
            with self.subTest(args=args):
                result, _, calls = run_demo_up(SET_ENV, args=args, env=old)
                self.assertEqual(result.returncode, 0, result.stderr)
                stop = self.at(calls, OLD_KRONIKA + "\n")
                self.assertNotIn("volume rm", calls)
                self.assertIn(f"docker volume rm {volumes}", result.stdout)
                self.assertLess(stop, self.at(calls, UP))

    def test_without_an_old_kronika_project_it_stops_nothing(self):
        result, _, calls = run_demo_up(SET_ENV)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("-p tumult-kronika", calls)

    def test_it_warns_when_docker_has_less_memory_than_the_limits(self):
        result, _, calls = run_demo_up(SET_ENV, env={"STUB_MEM": str(8 * GIB)})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Docker has 8.0 GB", result.stderr)
        # The number of the README, always with one decimal.
        self.assertIn(
            f"up to {default_limits() / 1024:.1f} GB of memory", result.stderr
        )
        self.assertIn("SIGNOZ=0 make demo", result.stderr)
        # A warning: the stack still starts.
        self.assertIn(UP, calls)

    def test_it_does_not_warn_when_docker_has_the_memory_of_the_limits(self):
        result, _, _ = run_demo_up(SET_ENV, env={"STUB_MEM": str(16 * GIB)})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("Warning", result.stderr)

    def test_without_signoz_the_stack_needs_less_memory(self):
        enough = str((default_limits() - signoz_limits()) * MIB)
        result, _, _ = run_demo_up(SET_ENV, env={"STUB_MEM": enough, "SIGNOZ": "0"})
        self.assertNotIn("Warning", result.stderr)
        result, _, _ = run_demo_up(SET_ENV, env={"STUB_MEM": enough})
        self.assertIn(
            f"up to {default_limits() / 1024:.1f} GB of memory", result.stderr
        )

    def test_the_forecast_profile_adds_its_memory(self):
        result, _, _ = run_demo_up(
            SET_ENV, env={"STUB_MEM": str(10 * GIB), "COMPOSE_PROFILES": "forecast"}
        )
        forecast = default_limits() + stack_limits()["forecastd"][0]
        self.assertIn(f"up to {forecast / 1024:.1f} GB of memory", result.stderr)

    def test_the_memory_limits_of_the_launcher_are_those_of_the_compose_files(self):
        script = LAUNCHER.read_text()
        limits = stack_limits()

        def constant(name):
            return int(re.search(rf"(?m)^{name}=(\d+)\b", script)[1])

        default = sum(mib for mib, profiled in limits.values() if not profiled)
        self.assertEqual(constant("LIMITS_MIB"), default)
        self.assertEqual(constant("SIGNOZ_MIB"), signoz_limits())
        self.assertEqual(constant("FORECAST_MIB"), limits["forecastd"][0])

    def test_it_keeps_the_values_of_an_existing_env_file(self):
        mine = "OTHER=1\nDEMO_PASSWORD=my-own-password\n"
        result, env, _ = run_demo_up(mine)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(env.startswith(mine))
        self.assertRegex(env_value(env, "KRONIKA_BOOTSTRAP_TOKEN"), r"^kro_.{20,}$")

    def test_a_new_env_file_is_for_its_owner_only(self):
        # It holds the tokens. Each rewrite moves
        # a file that only the owner can read, so they are never open.
        result, _, _ = run_demo_up()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(oct(result.env_mode), "0o600")
        self.assertTrue(result.moved)
        self.assertEqual(set(result.moved), {"-rw-------"})

    def test_a_rewritten_env_file_is_for_its_owner_only(self):
        # A copy of .env.example made by hand has the usual mode.
        example = (ROOT / ".env.example").read_text()
        result, env, _ = run_demo_up(example, env_mode=0o644)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(env_value(env, "KRONIKA_INGEST_TOKEN"), r"^kro_.{20,}$")
        self.assertEqual(oct(result.env_mode), "0o600")

    def test_an_env_file_for_its_owner_only_stays_so_when_rewritten(self):
        mine = "DEMO_PASSWORD=my-own-password\nKRONIKA_INGEST_TOKEN=\n"
        result, env, _ = run_demo_up(mine, env_mode=0o600)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(env_value(env, "KRONIKA_INGEST_TOKEN"), r"^kro_.{20,}$")
        self.assertEqual(oct(result.env_mode), "0o600")

    def test_an_env_file_with_every_value_set_is_for_its_owner_only_after_a_start(
        self,
    ):
        # No value to fill, so no rewrite: the start itself closes the file.
        result, _, _ = run_demo_up(SET_ENV, env_mode=0o644)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(oct(result.env_mode), "0o600")

    def test_an_open_tmp_file_of_a_stopped_run_does_not_open_the_env_file(self):
        # One empty value, so one rewrite: it reuses the open .env.tmp.
        mine = f"KRONIKA_BOOTSTRAP_TOKEN={BOOTSTRAP}\nKRONIKA_INGEST_TOKEN=\n"
        result, env, _ = run_demo_up(mine, env_mode=0o600, stale_tmp=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.moved, ["-rw-r--r--"])
        self.assertRegex(env_value(env, "KRONIKA_INGEST_TOKEN"), r"^kro_.{20,}$")
        self.assertEqual(oct(result.env_mode), "0o600")


class DemoSignInTests(unittest.TestCase):
    """One password for every person of the demo: DEMO_PASSWORD of .env, and
    admin without it."""

    def test_a_new_demo_has_the_password_admin_on_a_terminal_and_in_a_log(self):
        for run in (run_on_a_terminal, run_on_a_pipe):
            with self.subTest(run=run.__name__):
                result, env, _ = run_demo_up(run=run)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(env_value(env, "DEMO_PASSWORD"), "admin")
                self.assertIn(SHOWN, result.stdout)
                self.assertIn(
                    "\n  learner, reviewer, second-admin and bob have the same "
                    "password.\n",
                    result.stdout,
                )
                self.assertIn(SIGNOZ_SHOWN, result.stdout)
                self.assertEqual(result.stdout.count("Password:"), 2)
                self.assertNotIn("not shown", result.stdout)
                for key in OLD_KEYS:
                    self.assertNotIn(key, env)

    def test_a_password_of_ones_own_is_on_a_terminal_and_never_in_a_log(self):
        # The output of a start is often kept: in a log of CI, in a file, in
        # a ticket. A password a person chose does not go there.
        mine = SET_ENV + "DEMO_PASSWORD=my-own-password\n"
        shown, _, _ = run_demo_up(mine, ["--hints"], run=run_on_a_terminal)
        logged, _, _ = run_demo_up(mine, ["--hints"])
        self.assertEqual(shown.returncode, 0, shown.stderr)
        self.assertEqual(logged.returncode, 0, logged.stderr)
        self.assertIn("  Password:  my-own-password\n", shown.stdout)
        self.assertIn(NOT_SHOWN, logged.stdout)
        self.assertNotIn("my-own-password", logged.stdout + logged.stderr)
        for result in (shown, logged):
            self.assertIn(f"It is DEMO_PASSWORD in {result.repo}/.env.", result.stdout)
            self.assertNotIn(SHOWN, result.stdout)

    def test_a_password_of_the_shell_does_not_count(self):
        # The next start reads .env alone, so this one does too.
        result, _, _ = run_demo_up(SET_ENV, env={"DEMO_PASSWORD": "of-the-shell"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(SHOWN, result.stdout)

    def test_a_password_that_compose_or_json_reads_in_another_way_stops_the_start(self):
        for password in ('"admin"', "a b", "a$b", "a#b", "a\\b", "å"):
            with self.subTest(password=password):
                result, _, calls = run_demo_up(SET_ENV + f"DEMO_PASSWORD={password}\n")
                self.assertEqual(result.returncode, 2)
                self.assertIn("DEMO_PASSWORD in .env can have letters", result.stderr)
                self.assertNotIn(password, result.stderr)
                self.assertNotIn("docker compose", calls)

    def test_an_old_env_still_starts_and_one_line_says_what_is_not_read_any_more(self):
        result, env, calls = run_demo_up(OLD_ENV)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)
        said = [line for line in result.stdout.splitlines() if "not read" in line]
        self.assertEqual(len(said), 1, result.stdout)
        for key, value in OLD_KEYS.items():
            with self.subTest(key=key):
                self.assertIn(key, said[0])
                self.assertNotIn(value, result.stdout + result.stderr)
                # The file stays the file of its owner.
                self.assertEqual(env_value(env, key), value)
        self.assertIn("DEMO_PASSWORD", said[0])
        self.assertIn(SHOWN, result.stdout)
        clean, _, _ = run_demo_up(SET_ENV)
        self.assertNotIn("not read", clean.stdout)

    def test_a_demo_that_keeps_its_people_never_shows_a_password_that_does_not_work(
        self,
    ):
        for run in (run_on_a_terminal, run_on_a_pipe):
            with self.subTest(run=run.__name__):
                result, _, _ = run_demo_up(
                    OLD_ENV, env={"STUB_PEOPLE": json.dumps(OLD_PEOPLE)}, run=run
                )
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertNotIn("Password:  admin", result.stdout)
                self.assertNotIn("the same password", result.stdout)
                self.assertIn(
                    "Krönika refused DEMO_PASSWORD of .env for: admin, learner, "
                    "reviewer, second-admin, bob.",
                    result.stdout,
                )
                self.assertIn(
                    "'make demo-reset' deletes all the data of the demo", result.stdout
                )
                self.assertIn("sign in with admin again", result.stdout)
                for password in OLD_PEOPLE.values():
                    self.assertNotIn(password, result.stdout + result.stderr)

    def test_a_person_with_a_password_of_their_own_is_named_and_admin_still_shown(
        self,
    ):
        people = {"admin": "admin", "learner": "changed", "bob": "admin"}
        result, _, _ = run_demo_up(
            SET_ENV, ["--hints"], env={"STUB_PEOPLE": json.dumps(people)}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(SHOWN, result.stdout)
        self.assertIn("refused DEMO_PASSWORD of .env for: learner.", result.stdout)
        # reviewer and second-admin are not there yet: lab-setup makes them
        # with DEMO_PASSWORD, so no sign-in is tried and none is named.
        self.assertNotIn("POST /api/auth/login reviewer", result.asked)

    def test_hints_of_a_kronika_that_does_not_answer_show_no_password(self):
        result, _, _ = run_demo_up(SET_ENV, ["--hints"], env={"STUB_DAEMON_DOWN": "1"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("Password:  admin", result.stdout)
        self.assertIn("Krönika does not answer", result.stdout)

    def test_an_environment_that_is_no_demo_stops_the_start_before_docker_works(self):
        # Krönika would refuse to start with it, after a build of half an hour.
        for env_text, env in (
            (SET_ENV + "TUMULT_ENVIRONMENT=prod\n", {}),
            (SET_ENV, {"TUMULT_ENVIRONMENT": "prod"}),
        ):
            with self.subTest(env=env):
                result, _, calls = run_demo_up(env_text, env=env)
                self.assertEqual(result.returncode, 2)
                self.assertIn("TUMULT_ENVIRONMENT is 'prod'", result.stderr)
                self.assertIn("KRONIKA_DEMO_SIGN_IN=0", result.stderr)
                self.assertNotIn("docker compose", calls)

    def test_a_stack_without_the_demo_sign_in_takes_any_environment(self):
        strict = "TUMULT_ENVIRONMENT=prod\nKRONIKA_DEMO_SIGN_IN=0\n"
        long = SET_ENV + strict + "DEMO_PASSWORD=my-own-password\n"
        result, _, calls = run_demo_up(long)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)
        # Krönika then wants 12 characters, so admin does not do.
        result, _, calls = run_demo_up(SET_ENV + strict)
        self.assertEqual(result.returncode, 2)
        self.assertIn("12 characters", result.stderr)
        self.assertNotIn("docker compose", calls)

    def test_a_second_clone_says_at_once_that_it_goes_on_with_the_data_that_is_there(
        self,
    ):
        # A clone has a .env of its own, and the data is that of the machine.
        result, env, calls = run_demo_up(
            env={"STUB_DATA": DATA, "STUB_PEOPLE": json.dumps(OLD_PEOPLE)}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        said = f"the data of an earlier demo (the volume {DATA})"
        self.assertIn(said, result.stdout)
        self.assertIn("make demo-reset", result.stdout.split(said)[1].splitlines()[0])
        # Before the long part, and it deletes nothing.
        self.assertLess(
            result.stdout.index(said), result.stdout.index("Building every image")
        )
        self.assertNotIn(" down", calls)
        self.assertNotIn("volume rm", calls)
        # The stack starts, with tokens of this .env.
        self.assertIn(UP, calls)
        self.assertRegex(env_value(env, "KRONIKA_BOOTSTRAP_TOKEN"), r"^kro_.{20,}$")
        self.assertNotIn("Password:  admin", result.stdout)

    def test_only_the_first_start_of_a_clone_speaks_of_the_data_of_another(self):
        for name, env_text, args, data in (
            ("no data", None, (), ""),
            ("its own data", SET_ENV, (), DATA),
            ("a reset", None, ("--reset",), DATA),
        ):
            with self.subTest(name=name):
                result, _, _ = run_demo_up(env_text, args, env={"STUB_DATA": data})
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertNotIn("data of an earlier demo", result.stdout)

    def test_a_kronika_that_refuses_the_token_of_env_says_so_and_what_helps(self):
        # Its health check asks with that token, so nothing after it starts.
        fails = {"MOCK_DOCKER_FAILS": " up -d"}
        result, _, calls = run_demo_up(SET_ENV, env=fails)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not take KRONIKA_BOOTSTRAP_TOKEN of .env", result.stderr)
        self.assertIn("make demo-reset", result.stderr)
        self.assertNotIn(" down", calls)
        self.assertNotIn("Password:", result.stdout)
        # Another reason is not that one: compose gave its own message.
        known = {**fails, "STUB_VALID_TOKEN": BOOTSTRAP, "STUB_ME": ME_ADMIN}
        result, _, _ = run_demo_up(SET_ENV, env=known)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("KRONIKA_BOOTSTRAP_TOKEN", result.stderr)

    def test_the_demo_sign_in_is_in_the_demo_alone_and_its_ports_on_this_machine(self):
        setting = re.compile(r"^\s*KRONIKA_DEMO_SIGN_IN: (.+)$", re.M)
        # A file with the setting is a file of the demo stack.
        having = [
            path
            for path in sorted((ROOT / "docker").glob("*.yml"))
            if setting.search(path.read_text())
        ]
        self.assertEqual(having, [KRONIKA])
        self.assertEqual(
            setting.findall(KRONIKA.read_text()), ["${KRONIKA_DEMO_SIGN_IN:-1}"]
        )
        for path in having:
            for port in re.findall(
                r"(?m)^    ports:\n((?:      .*\n)+)", path.read_text()
            ):
                for line in re.findall(r"(?m)^      - (.+)$", port):
                    self.assertRegex(line, r'^"127\.0\.0\.1:[^"]+"$')
        for path in ("deploy/k8s/tumultd.yaml", "deploy/systemd/tumultd.service"):
            self.assertNotIn("KRONIKA_DEMO_SIGN_IN", (ROOT / path).read_text())

    def test_no_file_of_the_stack_reads_an_old_key(self):
        for path in (KRONIKA, LABS, DEMO):
            with self.subTest(file=path.name):
                text = path.read_text()
                for key in OLD_KEYS:
                    self.assertNotIn("${" + key, text)
                self.assertNotIn("demo-bob-", text)
        self.assertIn("${DEMO_PASSWORD:-admin}", KRONIKA.read_text())
        self.assertIn("${DEMO_PASSWORD:-admin}", LABS.read_text())


def config_of(ports):
    """What `docker compose config --format json` prints for a stack whose
    services publish `ports`, each (service, published, target). A published
    port may name a setting of .env, as ${NAME:-port}: the stand-in fills it
    in."""
    services = {}
    for name, published, target in ports:
        services.setdefault(name, {"ports": []})["ports"].append(
            {
                "mode": "ingress",
                "host_ip": "127.0.0.1",
                "target": target,
                "published": str(published),
                "protocol": "tcp",
            }
        )
    return json.dumps({"name": "tumult-demo", "services": services})


def stack_port_items():
    """Each host port of the one stack as its compose file writes it:
    (service, published, target). Published may be ${NAME:-port}."""
    found = []
    for name, block in stack_services().items():
        for item in list_items(block, "ports"):
            spec = re.fullmatch(r'"127\.0\.0\.1:(.+):(\d+)"', item)
            assert spec, item
            found.append((name, spec[1], int(spec[2])))
    return found


def free_port():
    """A port of 127.0.0.1 that nothing holds now."""
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def held_port(test):
    """A port of 127.0.0.1 that this test listens on until it ends, as a
    program on the machine that is not a container does."""
    listener = socket.socket()
    test.addCleanup(listener.close)
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    return listener.getsockname()[1]


def holder(name, project, port, target):
    """A running container as the start lists it: its name, its compose
    project and its ports."""
    return f"{name}|{project}|127.0.0.1:{port}->{target}/tcp"


class DemoPortTests(unittest.TestCase):
    """scripts/demo-up.sh checks the host ports of the stack before it
    deletes or builds anything: a taken port used to end a start of half an
    hour at its last step, with the stack half up."""

    def start(
        self, ports, containers=(), args=(), env_text=SET_ENV, env=None, tree=None
    ):
        return run_demo_up(
            env_text,
            args=args,
            tree=tree,
            env={
                "STUB_CONFIG": config_of(ports),
                "STUB_CONTAINERS": "\n".join(containers),
                **(env or {}),
            },
        )

    def assert_nothing_deleted_or_built(self, calls):
        self.assertNotIn(" down", calls)
        self.assertNotIn("docker build ", calls)
        self.assertNotIn(f"{ONE_STACK} build", calls)
        self.assertNotIn("docker pull", calls)
        self.assertNotIn(" up -d", calls)

    def test_a_port_of_another_project_stops_each_start_before_it_deletes_or_builds(
        self,
    ):
        ports = [("demo-postgres", 5433, 5432)]
        other = [holder("other-postgres", "shop", 5433, 5432)]
        # An old Krönika would stop, too: the check comes first.
        for args in ((), ("--start-only",), ("--reset",), ("--check",)):
            with self.subTest(args=args):
                result, _, calls = self.start(
                    ports, other, args=args, env={"STUB_OLD": "c0ffee"}
                )
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assert_nothing_deleted_or_built(calls)
                self.assertNotIn("-p tumult-kronika", calls)
                self.assertEqual(
                    result.stderr,
                    "The demo stack cannot start: a port it needs is taken. "
                    "Nothing is deleted or built.\n"
                    "\n"
                    "  127.0.0.1:5433 for demo-postgres, the database of the demo app\n"
                    "    Held by the container other-postgres of the compose project shop.\n"
                    "    Free it: docker stop other-postgres\n"
                    "    Or move it: set DEMO_POSTGRES_PORT to a free port in "
                    f"{result.repo}/.env\n"
                    "\n"
                    "Then run the command again. The addresses it prints follow "
                    "the ports in .env.\n",
                )

    def test_one_message_names_every_taken_port_and_its_holder(self):
        busy = held_port(self)
        ports = [
            ("demo-postgres", 5433, 5432),
            ("demo-app", busy, 8080),
            ("labs", 8088, 8000),
        ]
        containers = [
            holder("old-db", "", 5433, 5432),
            holder("tumult-demo-labs", "tumult-demo", 8088, 8000),
        ]
        result, _, calls = self.start(ports, containers)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assert_nothing_deleted_or_built(calls)
        self.assertIn("cannot start: 2 ports it needs are taken.", result.stderr)
        self.assertIn(
            "  127.0.0.1:5433 for demo-postgres, the database of the demo app\n"
            "    Held by the container old-db.\n"
            "    Free it: docker stop old-db\n",
            result.stderr,
        )
        self.assertIn(
            f"  127.0.0.1:{busy} for demo-app, the demo app\n"
            "    Held by a program on this machine, not by a container.\n"
            "    Free it: stop that program. This names it: "
            f"lsof -nP -iTCP:{busy} -sTCP:LISTEN\n"
            "    Or move it: set DEMO_APP_PORT to a free port in ",
            result.stderr,
        )
        # The labs shell of this stack holds its own port: the start
        # replaces it.
        self.assertNotIn("8088", result.stderr)

    def test_the_ports_of_the_stack_itself_and_of_an_old_kronika_let_it_start(self):
        ports = [("demo-postgres", 5433, 5432), ("tumultd", 14318, 4318)]
        ours = [
            holder("demo-postgres", "tumult-demo", 5433, 5432),
            holder("tumult-kronika-tumultd", "tumult-kronika", 14318, 4318),
        ]
        old = {"STUB_OLD": "c0ffee", "STUB_PS": "tumult-kronika-tumultd tumult-kronika"}
        result, env, calls = self.start(ports, ours, env=old)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)
        # The old Krönika stops and gives its ports back: Krönika keeps 14318.
        self.assertLess(self.at(calls, OLD_KRONIKA + "\n"), self.at(calls, UP))
        self.assertIsNone(env_value(env, "KRONIKA_HOST_HTTP_PORT"))
        self.assertIn("http://localhost:14318/", result.stdout)

    def test_a_free_port_lets_it_start(self):
        result, _, calls = self.start([("demo-app", free_port(), 8080)])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)

    def test_it_checks_the_ports_compose_gives_with_the_values_of_env(self):
        busy = held_port(self)
        ports = [("demo-postgres", "${DEMO_POSTGRES_PORT:-5433}", 5432)]
        other = [holder("other-postgres", "shop", 5433, 5432)]
        result, _, calls = self.start(
            ports, other, env_text=SET_ENV + f"DEMO_POSTGRES_PORT={busy}\n"
        )
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn(f"  127.0.0.1:{busy} for demo-postgres,", result.stderr)
        self.assertNotIn("5433", result.stderr)
        # The config of this start: the files, the .env and the profiles.
        self.assertIn(f"{ONE_STACK} config --format json\n", calls)
        moved = SET_ENV + f"DEMO_POSTGRES_PORT={free_port()}\n"
        result, _, calls = self.start(ports, other, env_text=moved)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)

    def test_without_signoz_the_port_of_signoz_is_not_checked(self):
        ports = [("signoz", 3301, 8080)]
        other = [holder("signoz", "observe", 3301, 8080)]
        result, _, calls = self.start(ports, other, env={"SIGNOZ": "0"})
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"{ONE_STACK} up -d{WITHOUT_SIGNOZ}\n", calls)
        result, _, _ = self.start(ports, other, env={"SIGNOZ": "1"})
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("  127.0.0.1:3301 for signoz,", result.stderr)
        self.assertIn("set SIGNOZ_PORT to a free port", result.stderr)

    def test_the_check_sees_the_port_kronika_moved_to(self):
        # A collector of another project on 14318 moves Krönika to 24318;
        # the check then asks about 24318, which the stack holds itself.
        ports = [("tumultd", "${KRONIKA_HOST_HTTP_PORT:-14318}", 4318)]
        containers = [
            holder("tumult-collector", "docker", 14318, 4318),
            holder("tumult-kronika-tumultd", "tumult-demo", 24318, 4318),
        ]
        result, env, calls = self.start(
            ports, containers, env={"STUB_PS": "tumult-collector docker"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env_value(env, "KRONIKA_HOST_HTTP_PORT"), "24318")
        self.assertIn(UP, calls)

    def test_the_message_names_the_setting_of_env_of_each_port_of_the_stack(self):
        items = stack_port_items()
        defaults = [
            (name, re.sub(r"\$\{\w+:-(\d+)\}", r"\1", published), target)
            for name, published, target in items
        ]
        others = [
            holder(f"other-{name}-{target}", "other", port, target)
            for name, port, target in defaults
        ]
        result, _, calls = self.start(items, others)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assert_nothing_deleted_or_built(calls)
        self.assertIn(
            f"cannot start: {len(items)} ports it needs are taken.", result.stderr
        )
        for name, port, target in defaults:
            setting, _ = PORT_SETTINGS[(name, target)]
            with self.subTest(service=name, port=port):
                block = result.stderr.split(f"  127.0.0.1:{port} for {name}, ", 1)[1]
                block = block.split("\n\n", 1)[0]
                self.assertIn(f"docker stop other-{name}-{target}\n", block)
                self.assertIn(f"Or move it: set {setting} to a free port in ", block)

    def test_a_python3_that_does_not_run_skips_the_check_and_says_so(self):
        def no_python(repo):
            python = repo.parent / "bin/python3"
            python.write_text("#!/bin/sh\nexit 1\n")
            python.chmod(0o755)

        ports = [("demo-postgres", 5433, 5432)]
        other = [holder("other-postgres", "shop", 5433, 5432)]
        result, _, calls = self.start(ports, other, tree=no_python)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(UP, calls)
        self.assertIn(
            "python3 does not run here, so the start does not check the ports "
            "of the stack first.",
            result.stderr,
        )

    def test_the_hints_and_the_dashboards_follow_the_ports_of_env(self):
        moved = SET_ENV + (
            "KRONIKA_HOST_HTTP_PORT=9318\nLABS_PORT=9088\nSIGNOZ_PORT=9301\n"
            "DEMO_APP_PORT=9080\nTUMULT_MCP_PORT=9100\n"
        )
        result, _, calls = run_demo_up(moved)
        self.assertEqual(result.returncode, 0, result.stderr)
        for address in (
            "http://localhost:9318/",
            "http://localhost:9088/",
            "http://localhost:9301/",
            "http://localhost:9080/orders",
            "http://localhost:9100/mcp",
        ):
            with self.subTest(address=address):
                self.assertIn(address, result.stdout)
        for default in (":14318", ":8088", ":3301", ":8080", ":3100"):
            with self.subTest(default=default):
                self.assertNotIn(f"localhost{default}", result.stdout)
        self.assertIn(
            "Start here: open http://localhost:9088/ and select", result.stdout
        )
        self.assertIn("import-dashboards http://localhost:9301 SIGNOZ=1\n", calls)

    def test_a_port_of_the_shell_wins_over_env_in_the_hints_as_in_compose(self):
        result, _, _ = run_demo_up(
            SET_ENV + "LABS_PORT=9088\n", args=["--hints"], env={"LABS_PORT": "9188"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("http://localhost:9188/", result.stdout)
        self.assertNotIn("9088", result.stdout)

    def at(self, calls, line):
        self.assertIn(line, calls)
        return calls.index(line)


# What the launcher builds from the tree when it pulls the images of a
# release: each service the stand-in names, but tumultd and tumult-mcp.
SERVICES = "tumultd seed tumult-mcp demo-app labs"
LOCAL_BUILD = f"{ONE_STACK} build seed demo-app labs\n"
FULL_BUILD = f"{ONE_STACK} build\n"
BUILDS_ALL = "Building every image of the demo stack from this tree"


def ahead_of_the_tag(repo):
    release_clone(repo)
    (repo / "scripts/demo-check.sh").write_text("#!/bin/sh\necho changed\n")
    git(repo, "commit", "-q", "-am", "after the release")


class DemoImagesTests(unittest.TestCase):
    """make demo pulls the images of tumult, tumultd and tumult-mcp when the
    tree is the release of its version, and builds them from the tree when
    it is not: it never runs an image of other code than the tree holds."""

    def start(self, tree=release_clone, env_text=SET_ENV, env=None):
        result, _, calls = run_demo_up(
            env_text, tree=tree, env={"STUB_SERVICES": SERVICES, **(env or {})}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        return result, calls

    def assert_builds_all(self, result, calls, reason, tried_to_pull=False):
        self.assertEqual("docker pull" in calls, tried_to_pull)
        self.assertNotIn("docker tag", calls)
        self.assertLess(self.at(calls, BUILD_BASE), self.at(calls, FULL_BUILD))
        self.assertLess(self.at(calls, FULL_BUILD), self.at(calls, UP))
        self.assertIn(f"{BUILDS_ALL}: {reason}.", result.stdout)

    def at(self, calls, line):
        self.assertIn(line, calls)
        return calls.index(line)

    def test_a_clone_at_the_tag_of_its_version_pulls_the_images_of_the_release(
        self,
    ):
        result, calls = self.start()
        pulls = self.at(calls, RELEASE_PULLS)
        tags = self.at(calls, RELEASE_TAGS)
        self.assertLess(pulls, tags)
        # The labs image takes tumult from the image named tumult.
        self.assertLess(tags, self.at(calls, LOCAL_BUILD))
        self.assertLess(self.at(calls, LOCAL_BUILD), self.at(calls, UP))
        self.assertNotIn(BUILD_BASE, calls)
        self.assertNotIn(FULL_BUILD, calls)
        self.assertIn(
            f"Pulling the images of release {RELEASE}: tumult, tumultd and "
            "tumult-mcp.",
            result.stdout,
        )
        self.assertIn("TUMULT_BUILD=1 builds them from this tree", result.stdout)
        self.assertNotIn(BUILDS_ALL, result.stdout)

    def test_the_daemon_image_gets_the_name_kronika_image_gives_it(self):
        own = f"docker tag ghcr.io/mwigge/tumultd:{RELEASE} "
        _, calls = self.start(env_text=SET_ENV + "KRONIKA_IMAGE=env-kronika:1\n")
        self.assertIn(f"{own}env-kronika:1\n", calls)
        # Compose takes the value of the shell before the one of .env.
        _, calls = self.start(
            env_text=SET_ENV + "KRONIKA_IMAGE=env-kronika:1\n",
            env={"KRONIKA_IMAGE": "shell-kronika:2"},
        )
        self.assertIn(f"{own}shell-kronika:2\n", calls)

    def test_tumult_build_1_builds_every_image_of_a_release_clone_from_its_tree(
        self,
    ):
        result, calls = self.start(env={"TUMULT_BUILD": "1"})
        self.assert_builds_all(result, calls, "TUMULT_BUILD=1 asks for it")

    def test_a_tree_ahead_of_the_tag_of_its_version_builds_every_image(self):
        result, calls = self.start(tree=ahead_of_the_tag)
        self.assert_builds_all(
            result,
            calls,
            f"this tree is not the release {RELEASE} (HEAD is not the tag v{RELEASE})",
        )

    def test_a_version_with_no_tag_in_the_clone_builds_every_image(self):
        result, calls = self.start(tree=lambda repo: release_clone(repo, "v9.9.8"))
        self.assert_builds_all(
            result,
            calls,
            f"this tree is not the release {RELEASE} (HEAD is not the tag v{RELEASE})",
        )

    def test_a_release_clone_with_local_changes_builds_every_image(self):
        def changed(repo):
            release_clone(repo)
            (repo / "scripts/demo-check.sh").write_text("#!/bin/sh\necho changed\n")

        def added(repo):
            release_clone(repo)
            (repo / "new-plugin.sh").write_text("#!/bin/sh\n")

        for tree in (changed, added):
            with self.subTest(tree=tree.__name__):
                result, calls = self.start(tree=tree)
                self.assert_builds_all(
                    result, calls, "this tree has local changes (see git status)"
                )

    def test_a_pull_that_fails_builds_every_image_from_the_tree(self):
        # A release before 3.1.1 has no image for arm64.
        result, calls = self.start(
            env={"MOCK_DOCKER_FAILS": f"pull ghcr.io/mwigge/tumultd:{RELEASE}"}
        )
        self.assert_builds_all(
            result,
            calls,
            f"the images of release {RELEASE} could not be pulled for this machine",
            tried_to_pull=True,
        )

    def test_a_folder_that_is_no_git_clone_builds_every_image(self):
        def unversioned(repo):
            (repo / "Cargo.toml").write_text(
                f'[workspace.package]\nversion = "{RELEASE}"\n'
            )

        result, calls = self.start(tree=unversioned)
        self.assert_builds_all(
            result,
            calls,
            f"this tree is not the release {RELEASE} (HEAD is not the tag v{RELEASE})",
        )

    def test_a_git_that_answers_nothing_never_makes_a_tree_the_release(self):
        # The stand-in git of the installer tests answers every call with
        # nothing: an empty HEAD is no tag.
        def silent_git(repo):
            release_clone(repo)
            stub = repo.parent / "bin/git"
            stub.write_text("#!/bin/sh\nexit 0\n")
            stub.chmod(0o755)

        result, calls = self.start(tree=silent_git)
        self.assert_builds_all(
            result,
            calls,
            f"this tree is not the release {RELEASE} (HEAD is not the tag v{RELEASE})",
        )

    def test_a_tree_with_no_version_builds_every_image(self):
        result, calls = self.start(tree=None)
        self.assert_builds_all(result, calls, "Cargo.toml names no version")


def service(compose, name):
    """The text of one service of a compose file."""
    match = re.search(
        rf"^  {re.escape(name)}:\n(.*?)(?=^  \S|^\S|\Z)", compose, re.M | re.S
    )
    assert match, f"no service {name}"
    return match[1]


def top_level(text, key):
    """The text of one top-level section of a YAML file, or None."""
    match = re.search(rf"^{re.escape(key)}:\n(.*?)(?=^\S|\Z)", text, re.M | re.S)
    return match[1] if match else None


def service_names(compose):
    """The names of the services of a compose file, in order."""
    return re.findall(r"^  ([\w-]+):$", top_level(compose, "services"), re.M)


def stack_services():
    """The text of each service of the one stack, by name. What the labs
    file adds to tumultd is left out: scripts/test-container-images.py reads
    it."""
    found = {}
    for path in (DEMO, KRONIKA, LABS):
        text = path.read_text()
        for name in service_names(text):
            if (path, name) != (LABS, "tumultd"):
                found[name] = service(text, name)
    return found


def list_items(block, key):
    """The items of the list `key` of a service, comments left out."""
    match = re.search(rf"^    {key}:\n((?:      .*\n)+)", block, re.M)
    if not match:
        return []
    items = re.findall(r"^      - (.+)$", match[1], re.M)
    return [re.sub(r"\s+#.*$", "", item) for item in items]


def pipelines(config):
    """The exporters of each pipeline of a collector config, by name."""
    found, name = {}, None
    for line in config.split("\n  pipelines:\n", 1)[1].splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        if not line.startswith("    "):
            break
        header = re.fullmatch(r"    (\S+):", line)
        if header:
            name = header[1]
            found[name] = []
            continue
        listed = re.fullmatch(r"      exporters: \[(.*)\]", line)
        if listed:
            found[name] = [item.strip() for item in listed[1].split(",")]
    return found


def exporters(config):
    """The exporters a collector config defines, by name, with their text."""
    section = top_level(config, "exporters") or ""
    return dict(re.findall(r"^  (\S+):\n((?:    .*\n|\s*\n)*)", section, re.M))


def memory_mib(block):
    """The memory limit of a service in MiB, or None when it has none."""
    found = re.search(
        r"^        limits:\n(?:          .*\n)*?          memory: (\d+)([MG])$",
        block,
        re.M,
    )
    if not found:
        return None
    return int(found[1]) * (1024 if found[2] == "G" else 1)


def stack_profiles():
    """The profiles that the services of the one stack name, sorted."""
    found = set()
    for block in stack_services().values():
        listed = re.search(r"^    profiles: \[([^\]]*)\]$", block, re.M)
        if listed:
            found.update(name.strip(' "') for name in listed[1].split(","))
    return sorted(found)


def stack_limits():
    """The memory limit in MiB of each service of the one stack, and whether
    a profile holds it back, by name."""
    return {
        name: (memory_mib(block), "    profiles:" in block)
        for name, block in stack_services().items()
    }


def host_ports(block):
    """The host address and port of each port a service publishes, with the
    defaults of the variables filled in. The address is None when the port
    is published on every address."""
    found = set()
    for item in list_items(block, "ports"):
        spec = re.sub(r"\$\{\w+:-([^}]*)\}", r"\1", item.strip('"')).split(":")
        found.add((spec[0] if len(spec) == 3 else None, int(spec[-2])))
    return found


def make_dry_run(*args, env_file=None):
    """The commands `make -n` prints for `args`, on a copy of the Makefile
    with `env_file` as its .env (none by default)."""
    env = {k: v for k, v in os.environ.items() if k not in CALLER_SETTINGS}
    with tempfile.TemporaryDirectory() as directory:
        shutil.copy(ROOT / "Makefile", Path(directory) / "Makefile")
        if env_file is not None:
            (Path(directory) / ".env").write_text(env_file)
        result = subprocess.run(
            ["make", "-n", "--no-print-directory", "-C", directory, *args],
            env=env,
            capture_output=True,
            text=True,
            timeout=30,
            check=True,
        )
    return result.stdout.splitlines()


class OneStackTests(unittest.TestCase):
    """The demo, Krönika and the learn labs are one compose project, tumult-demo."""

    def test_the_demo_kronika_and_the_labs_are_one_compose_project(self):
        for path in (DEMO, KRONIKA, LABS):
            with self.subTest(file=path.name):
                self.assertRegex(path.read_text(), r"(?m)^name: tumult-demo$")
        makefile = (ROOT / "Makefile").read_text()
        self.assertRegex(makefile, rf"(?m)^COMPOSE_DEMO\s*=\s*{re.escape(ONE_STACK)}$")
        self.assertIn(f'COMPOSE="{ONE_STACK}"\n', LAUNCHER.read_text())

    def test_the_tour_of_the_labs_shell_took_the_place_of_the_control_panel(self):
        services = stack_services()
        self.assertNotIn("demo-control-panel", sorted(services))
        for name, block in services.items():
            with self.subTest(service=name):
                self.assertNotIn(8087, {port for _, port in host_ports(block)})
        self.assertFalse((ROOT / "demo/control-panel").exists())
        self.assertFalse((ROOT / "docker/Dockerfile.demo-control-panel").exists())
        for path in (
            "Makefile",
            ".github/workflows/ci.yml",
            ".github/dependabot.yml",
            "CONTRIBUTING.md",
            "README.md",
            "demo/README.md",
            "demo/CONTRACT.md",
            "scripts/demo-up.sh",
            "scripts/demo-check.sh",
        ):
            with self.subTest(path=path):
                text = (ROOT / path).read_text()
                self.assertNotIn("control-panel", text)
                self.assertNotIn("control panel", text.lower())
                self.assertNotIn("8087", text)

    def test_the_stack_has_one_network_and_one_more_for_the_docker_proxy(self):
        # Krönika and the labs name no network: their services join the default
        # one. Only docker-proxy is off it, on a network it shares with tumultd.
        self.assertEqual(top_level(DEMO.read_text(), "networks"), DEFAULT_NETWORK)
        self.assertIsNone(top_level(KRONIKA.read_text(), "networks"))
        self.assertEqual(
            top_level(LABS.read_text(), "networks").strip(),
            "docker-calls:\n    internal: true",
        )
        named = {
            name: found[1]
            for name, block in stack_services().items()
            if (found := re.search(r"(?m)^    networks:(.*)$", block))
        }
        self.assertEqual(named, {"docker-proxy": " [docker-calls]"})
        # What the labs file adds to tumultd of the Krönika file keeps it on
        # the default network too.
        self.assertIn("\n    networks: [default, docker-calls]\n", LABS.read_text())

    def test_every_port_of_the_stack_binds_loopback(self):
        for name, block in stack_services().items():
            ports = list_items(block, "ports")
            with self.subTest(service=name):
                for port in ports:
                    self.assertRegex(port, r'^"127\.0\.0\.1:[^"]+"$')

    def test_every_host_port_of_the_stack_is_a_setting_of_env_with_its_old_default(
        self,
    ):
        found = {}
        for name, published, target in stack_port_items():
            setting = re.fullmatch(r"\$\{(\w+):-(\d+)\}", published)
            self.assertTrue(setting, f"{name} publishes {published}")
            found[(name, target)] = (setting[1], int(setting[2]))
        self.assertEqual(found, PORT_SETTINGS)
        # .env.example and the ports table of the demo README name each one.
        example = (ROOT / ".env.example").read_text()
        readme = (ROOT / "demo/README.md").read_text()
        for setting, port in PORT_SETTINGS.values():
            with self.subTest(setting=setting):
                self.assertRegex(example, rf"(?m)^# {setting}={port}$")
                self.assertRegex(readme, rf"(?m)^\| {port} \| .+ \| `{setting}` \|$")

    def test_demo_check_asks_tumult_mcp_and_the_collector_on_the_ports_of_env(self):
        # The lines of demo-check.sh that set the two addresses, run with an
        # .env that moves both ports.
        script = (ROOT / "scripts/demo-check.sh").read_text()
        lines = [
            re.search(rf"(?ms)^{name}\(\) {{\n.*?^}}\n", script)[0]
            for name in ("env_value", "host_port")
        ] + re.findall(r"(?m)^(?:MCP_URL|COLLECTOR_METRICS_URL)=.*\n", script)
        self.assertEqual(len(lines), 4, lines)
        env = {
            key: value
            for key, value in caller_env().items()
            if key not in ("MCP_URL", "COLLECTOR_METRICS_URL")
        }

        def addresses(dotenv_text):
            with tempfile.TemporaryDirectory() as directory:
                dotenv = Path(directory) / ".env"
                dotenv.write_text(dotenv_text)
                shown = subprocess.run(
                    [
                        "bash",
                        "-c",
                        "".join(lines) + 'echo "$MCP_URL $COLLECTOR_METRICS_URL"',
                    ],
                    env={**env, "ENV_FILE": str(dotenv)},
                    capture_output=True,
                    text=True,
                    timeout=10,
                )
            self.assertEqual(shown.returncode, 0, shown.stderr)
            return shown.stdout

        self.assertEqual(
            addresses("TUMULT_MCP_PORT=9100\nCOLLECTOR_METRICS_PORT=9888\n"),
            "http://127.0.0.1:9100 http://localhost:9888/metrics\n",
        )
        self.assertEqual(
            addresses(""), "http://127.0.0.1:3100 http://localhost:18888/metrics\n"
        )

    def test_the_collector_publishes_no_otlp_port(self):
        # tumultd of Krönika takes 14317 and 14318. The collector keeps only
        # its self-telemetry, where demo-check counts the spans.
        services = stack_services()
        self.assertEqual(
            list_items(services["tumult-collector"], "ports"),
            ['"127.0.0.1:${COLLECTOR_METRICS_PORT:-18888}:8888"'],
        )
        self.assertEqual(
            list_items(services["tumultd"], "ports"),
            [
                '"127.0.0.1:${KRONIKA_HOST_GRPC_PORT:-14317}:4317"',
                '"127.0.0.1:${KRONIKA_HOST_HTTP_PORT:-14318}:4318"',
            ],
        )

    def test_signoz_runs_by_default_on_loopback_3301(self):
        services = stack_services()
        # forecastd and the two stand-ins wait for a profile; SigNoz is in the
        # default set.
        profiled = {
            name for name, block in services.items() if "    profiles:" in block
        }
        self.assertEqual(
            profiled, {"forecastd", "dynatrace-stand-in", "incident-stand-ins"}
        )
        self.assertEqual(
            list_items(services["signoz"], "ports"),
            ['"127.0.0.1:${SIGNOZ_PORT:-3301}:8080"'],
        )
        # The collector starts once SigNoz is healthy: its ClickHouse
        # exporter needs SigNoz at start.
        collector = services["tumult-collector"]
        depends = collector.split("    depends_on:\n", 1)[1]
        self.assertTrue(
            depends.startswith(
                "      signoz:\n        condition: service_healthy\n"
                "      signoz-ingester:\n        condition: service_healthy\n"
            ),
            depends,
        )

    def test_the_demo_and_the_observe_bundle_run_the_same_signoz(self):
        # The names of the containers, the host ports and the network differ.
        observe = (ROOT / "docker/docker-compose.observability.yml").read_text()
        own = re.compile(
            r"^    (?:container_name|ports|networks):.*\n(?:      .*\n)*", re.M
        )
        comment = re.compile(r"^ *#.*\n", re.M)

        def shared(text):
            return comment.sub("", own.sub("", text)).strip()

        for name in SIGNOZ_SERVICES:
            with self.subTest(service=name):
                demo = shared(stack_services()[name])
                self.assertIn("healthcheck:", demo)
                self.assertEqual(demo, shared(service(observe, name)))

    def test_signoz_makes_its_account_and_reports_to_nobody(self):
        lines = stack_services()["signoz"]
        for setting in (
            'SIGNOZ_USER_ROOT_ENABLED: "true"',
            "SIGNOZ_USER_ROOT_EMAIL: ${SIGNOZ_EMAIL:-",
            "SIGNOZ_USER_ROOT_PASSWORD: ${SIGNOZ_PASSWORD:-",
            'SIGNOZ_STATSREPORTER_ENABLED: "false"',
            'SIGNOZ_ANALYTICS_ENABLED: "false"',
        ):
            with self.subTest(setting=setting):
                self.assertIn(f"      {setting}", lines)

    def test_no_pipeline_to_signoz_takes_made_up_spans(self):
        config = (COLLECTOR / "config.yaml").read_text()
        rule = re.search(r"^  filter/made_up:\n((?:    .*\n)+)", config, re.M)[1]
        self.assertIn('resource.attributes["tumult.synthetic"] == true', rule)
        service = config[config.index("\nservice:\n") :]
        traces = re.search(r"^    traces:\n((?:      .*\n)+)", service, re.M)[1]
        self.assertIn("otlp_grpc/signoz", traces)
        self.assertRegex(traces, r"processors: \[.*\bfilter/made_up\b.*\]")
        # The files that the demo merges into it change no processor.
        for name in ("signoz-0.yaml", "signoz-1.yaml"):
            self.assertNotIn("processors", (COLLECTOR / name).read_text())

    def test_the_collector_reads_the_pipelines_to_the_daemon_and_to_signoz(self):
        collector = stack_services()["tumult-collector"]
        command = re.search(r"^    command: (\[.*\])$", collector, re.M)[1]
        self.assertEqual(
            json.loads(command),
            [
                "--config=/etc/otelcol-contrib/config.yaml",
                "--config=/etc/otelcol-contrib/tumultd.yaml",
                "--config=/etc/otelcol-contrib/signoz-${SIGNOZ:-1}.yaml",
            ],
        )
        self.assertIn("      - ./tumult-collector:/etc/otelcol-contrib:ro\n", collector)
        for name in ("config.yaml", "tumultd.yaml", "signoz-0.yaml", "signoz-1.yaml"):
            with self.subTest(file=name):
                self.assertTrue((COLLECTOR / name).is_file())

    def test_without_signoz_no_pipeline_sends_to_signoz(self):
        # The collector merges signoz-0.yaml into config.yaml. A list is
        # replaced, not added to, so each list names every other exporter.
        base = pipelines((COLLECTOR / "config.yaml").read_text())
        off = pipelines((COLLECTOR / "signoz-0.yaml").read_text())
        self.assertEqual(sorted(off), ["logs", "metrics", "traces"])
        signoz = ("clickhouse", "otlp_grpc/signoz")
        for name, listed in off.items():
            with self.subTest(pipeline=name):
                self.assertEqual(listed, [e for e in base[name] if e not in signoz])
        # Every other pipeline of config.yaml sends to SigNoz in no other way.
        for name in set(base) - set(off):
            with self.subTest(pipeline=name):
                self.assertFalse(set(base[name]) & set(signoz))

    def test_with_signoz_each_pipeline_sends_to_signoz_as_in_the_observe_bundle(self):
        # config.yaml is also the collector of the observe bundle, which
        # sends to SigNoz. signoz-1.yaml names the same lists again.
        observe = (ROOT / "docker/docker-compose.observability.yml").read_text()
        self.assertIn(
            '["--config=/etc/otelcol-contrib/config.yaml"]',
            service(observe, "tumult-collector"),
        )
        base = pipelines((COLLECTOR / "config.yaml").read_text())
        on = pipelines((COLLECTOR / "signoz-1.yaml").read_text())
        self.assertEqual(sorted(on), ["logs", "metrics", "traces"])
        for name, listed in on.items():
            with self.subTest(pipeline=name):
                self.assertEqual(listed, base[name])
                self.assertIn("otlp_grpc/signoz", listed)
        self.assertIn("clickhouse", on["traces"])

    def test_the_collector_sends_traces_and_the_host_to_the_daemon_of_the_stack(self):
        collector = stack_services()["tumult-collector"]
        environment = collector.split("    environment:\n", 1)[1]
        self.assertIn("      TUMULTD_OTLP_ENDPOINT: http://tumultd:4318\n", environment)
        self.assertIn(
            "      TUMULTD_INGEST_TOKEN: ${KRONIKA_INGEST_TOKEN:-}\n", environment
        )
        # A fixed demo machine id: the host entity and the spans get it as
        # host.id, the same on any Docker host.
        self.assertIn(
            "      - ./tumult-collector/demo-machine-id:/etc/machine-id:ro\n", collector
        )
        daemon = (COLLECTOR / "tumultd.yaml").read_text()
        found = pipelines(daemon)
        self.assertEqual(
            found,
            {
                "traces/tumultd": ["otlp_http/tumultd"],
                "logs/entity_events": ["otlp_http/tumultd"],
            },
        )
        # A pipeline that config.yaml names too would replace that one.
        self.assertFalse(
            set(found) & set(pipelines(COLLECTOR.joinpath("config.yaml").read_text()))
        )
        exporter = exporters(daemon)["otlp_http/tumultd"]
        self.assertIn("    endpoint: ${env:TUMULTD_OTLP_ENDPOINT}\n", exporter)
        self.assertIn(
            '      authorization: "Bearer ${env:TUMULTD_INGEST_TOKEN}"\n', exporter
        )

    def test_mcp_sends_the_runs_of_the_demo_to_the_daemon_of_the_stack(self):
        services = stack_services()
        self.assertIn("tumultd", services)
        environment = services["tumult-mcp"].split("    environment:\n", 1)[1]
        self.assertIn("      TUMULT_DAEMON_URL: http://tumultd:4318\n", environment)
        self.assertIn(
            "      TUMULT_DAEMON_TOKEN: ${TUMULT_MCP_DAEMON_TOKEN:-}\n", environment
        )
        # Agents talk to this container: it never holds the token of admin.
        self.assertNotIn("${KRONIKA_BOOTSTRAP_TOKEN", services["tumult-mcp"])
        example = (ROOT / ".env.example").read_text()
        self.assertRegex(example, r"(?m)^# TUMULT_MCP_DAEMON_TOKEN=$")

    def test_every_service_of_the_stack_has_memory_and_cpu_limits(self):
        for name, block in stack_services().items():
            with self.subTest(service=name):
                limits = re.search(
                    r"^    deploy:\n      resources:\n        limits:\n"
                    r"((?:          .*\n)+)",
                    block,
                    re.M,
                )
                self.assertIsNotNone(limits, "no deploy.resources.limits")
                self.assertRegex(limits[1], r'(?m)^          cpus: "\d+(\.\d+)?"$')
                self.assertRegex(limits[1], r"(?m)^          memory: \d+[MG]$")
                self.assertNotIn("mem_limit", block)

    def test_the_demo_file_alone_still_starts_the_targets_of_the_examples(self):
        # The examples proof starts demo-postgres and demo-app from this
        # file alone, with no .env: a required value, or a dependency on a
        # service of Krönika, would stop it.
        demo = DEMO.read_text()
        self.assertEqual(re.findall(r"\$\{(\w+):?\?", demo), [])
        proof = (ROOT / ".github/workflows/examples-proof.yml").read_text()
        steps = proof.split("      - name: ")
        loads = [step for step in steps if "-f docker-compose.demo.yml" in step]
        self.assertEqual(len(loads), 2)
        names = set(service_names(demo))
        for name in names:
            block = service(demo, name)
            needs = re.findall(r"^      ([\w-]+):\n        condition:", block, re.M)
            with self.subTest(service=name):
                self.assertLessEqual(set(needs), names)

    def test_make_demo_is_the_one_command_and_runs_the_launcher(self):
        self.assertEqual(make_dry_run("demo"), ["sh scripts/demo-up.sh"])
        self.assertEqual(make_dry_run("demo-reset"), ["sh scripts/demo-up.sh --reset"])
        # The check starts the stack itself, from nothing, with the launcher.
        self.assertEqual(
            make_dry_run("demo-check"), ["bash scripts/demo-check.sh --mode full"]
        )

    def test_demo_stop_stops_every_service_and_keeps_the_data(self):
        self.assertEqual(
            make_dry_run("demo-stop"),
            [
                f"{ONE_STACK} --profile forecast --profile dynatrace-stand-in --profile incident-stand-ins down"
            ],
        )

    def test_the_ui_targets_are_aliases_of_the_demo_targets(self):
        makefile = (ROOT / "Makefile").read_text()
        for alias, target in (
            ("ui", "demo"),
            ("ui-down", "demo-stop"),
            ("ui-reset", "demo-reset"),
        ):
            with self.subTest(alias=alias):
                self.assertRegex(makefile, rf"(?m)^{alias}: {target}\n(?!\t)")
                self.assertEqual(make_dry_run(alias), make_dry_run(target))

    def test_signoz_0_of_the_command_line_reaches_the_launcher_and_the_check(self):
        # Both read the SIGNOZ of .env themselves when the command line
        # names none.
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            shutil.copy(ROOT / "Makefile", root / "Makefile")
            (root / "scripts").mkdir()
            for script in ("demo-up.sh", "demo-check.sh"):
                (root / "scripts" / script).write_text(
                    f'echo "{script} SIGNOZ=${{SIGNOZ:-unset}} $*"\n'
                )
            # make runs for real here: a docker of the target would fail
            # the test, and never reach the Docker of the machine.
            stub = root / "bin"
            stub.mkdir()
            (stub / "docker").write_text('#!/bin/sh\necho "docker $*" >&2\nexit 1\n')
            (stub / "docker").chmod(0o755)
            env = {k: v for k, v in os.environ.items() if k not in CALLER_SETTINGS}
            env["PATH"] = f"{stub}:{os.environ['PATH']}"
            ran = {"demo": "demo-up.sh", "demo-check": "demo-check.sh"}
            given = {"demo": "", "demo-check": "--mode full"}
            for target, script in ran.items():
                for args, seen in (((), "unset"), (("SIGNOZ=0",), "0")):
                    with self.subTest(target=target, args=args):
                        result = subprocess.run(
                            ["make", "-s", "--no-print-directory", "-C", directory]
                            + [target, *args],
                            env=env,
                            capture_output=True,
                            text=True,
                            timeout=30,
                        )
                        self.assertEqual(result.returncode, 0, result.stderr)
                        self.assertEqual(
                            result.stdout,
                            f"{script} SIGNOZ={seen} {given[target]}\n",
                        )

    def test_demo_down_removes_the_containers_of_every_profile_and_the_data(self):
        down = [line for line in make_dry_run("demo-down") if " down " in line]
        self.assertEqual(len(down), 1, down)
        self.assertTrue(
            down[0].startswith(
                f"{ONE_STACK} --profile forecast --profile dynatrace-stand-in --profile incident-stand-ins down -v"
            ),
            down,
        )


class KronikaStub:
    """Krönika as scripts/mcp-token.py asks it, on a loopback port: it keeps
    each request, and answers with what the test gives."""

    def __init__(self, answers):
        self.asked = []
        stub = self

        class Handler(BaseHTTPRequestHandler):
            def answer(self):
                size = int(self.headers.get("Content-Length") or 0)
                body = json.loads(self.rfile.read(size) or b"null")
                call = f"{self.command} {self.path}"
                stub.asked.append((call, self.headers.get("Authorization"), body))
                status, answer = answers[call]
                data = json.dumps(answer).encode()
                self.send_response(status)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            do_GET = do_POST = answer

            def log_message(self, *args):
                return

        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_port
        self.thread = Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


class McpTokenTests(unittest.TestCase):
    """make mcp-token gives the agent of a user of the demo a token."""

    MADE = (
        201,
        {
            "id": "t-1",
            "token": "kro_for_my_agent_0123456789",
            "expires_at_ns": time.time_ns() + 30 * 86_400 * 10**9,
        },
    )

    def run_it(self, env_file):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "scripts/proof").mkdir(parents=True)
            for name in ("scripts/mcp-token.py", "scripts/proof/ports.py"):
                shutil.copy(ROOT / name, root / name)
            if env_file is not None:
                (root / ".env").write_text(env_file)
            env = {k: v for k, v in os.environ.items() if not k.endswith("_PORT")}
            return subprocess.run(
                [sys.executable, "-B", str(root / "scripts/mcp-token.py")],
                env=env,
                capture_output=True,
                text=True,
                timeout=30,
            )

    def env_of(self, daemon):
        return (
            f"KRONIKA_BOOTSTRAP_TOKEN={BOOTSTRAP}\nTUMULT_MCP_PORT=9100\n"
            f"KRONIKA_HOST_HTTP_PORT={daemon.port}\n"
        )

    def test_it_makes_an_operator_and_prints_the_settings_of_a_client(self):
        answers = {
            "POST /api/users": (201, {"id": "u-agent"}),
            "POST /api/tokens": self.MADE,
        }
        with KronikaStub(answers) as daemon:
            result = self.run_it(self.env_of(daemon))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual({who for _, who, _ in daemon.asked}, {f"Bearer {BOOTSTRAP}"})
        self.assertEqual(
            [(call, body) for call, _, body in daemon.asked],
            [
                ("POST /api/users", {"username": "demo-agent", "role": "operator"}),
                (
                    "POST /api/tokens",
                    {"name": "make mcp-token", "user_id": "u-agent", "kind": "mcp"},
                ),
            ],
        )
        settings = json.loads(result.stdout[result.stdout.index("{") :])
        self.assertEqual(
            settings["mcpServers"]["tumult-demo"],
            {
                "type": "http",
                "url": "http://localhost:9100/mcp",
                "headers": {"Authorization": "Bearer kro_for_my_agent_0123456789"},
            },
        )
        self.assertIn("for 30 days", result.stdout)
        # Admin's token stays in .env.
        self.assertNotIn(BOOTSTRAP, result.stdout + result.stderr)

    def test_a_second_agent_gets_a_token_of_the_same_user(self):
        listed = [{"id": "u-1", "username": "admin"}]
        listed += [{"id": "u-agent", "username": "demo-agent"}]
        answers = {
            "POST /api/users": (409, {"error": "username exists"}),
            "GET /api/users": (200, {"users": listed}),
            "POST /api/tokens": self.MADE,
        }
        with KronikaStub(answers) as daemon:
            result = self.run_it(self.env_of(daemon))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(daemon.asked[-1][2]["user_id"], "u-agent")

    def test_a_refusal_is_said_with_its_reason_and_prints_no_settings(self):
        answers = {
            "POST /api/users": (201, {"id": "u-agent"}),
            "POST /api/tokens": (409, {"error": "a user holds at most 20 live"}),
        }
        with KronikaStub(answers) as daemon:
            result = self.run_it(self.env_of(daemon))
        self.assertEqual((result.returncode, result.stdout), (1, ""))
        self.assertEqual(
            result.stderr,
            "Krönika refused to make the token: HTTP 409: a user holds at most 20 "
            "live\n",
        )

    def test_without_a_stack_it_says_to_start_one(self):
        result = self.run_it(None)
        self.assertEqual((result.returncode, result.stdout), (1, ""))
        self.assertIn("Start the stack: make demo", result.stderr)
        with KronikaStub({}) as daemon:
            env_file = self.env_of(daemon)
        result = self.run_it(env_file)
        self.assertEqual((result.returncode, result.stdout), (1, ""))
        self.assertIn("Krönika did not answer at http://127.0.0.1:", result.stderr)
        self.assertIn("Start the stack: make demo", result.stderr)

    def test_make_mcp_token_runs_it(self):
        self.assertEqual(make_dry_run("mcp-token"), ["python3 scripts/mcp-token.py"])


# The one network of the stack: the default network of the project.
DEFAULT_NETWORK = "  default:\n    name: tumult-demo\n"


def run_start(*args, with_aqe=False, daemon="https://tumultd.example.test:4318"):
    """Run start.sh from a copy of the repository root with a docker that logs
    its calls, and that reads the URL of the `daemon` as Compose does."""
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        repo = root / "repo"
        (repo / "docker").mkdir(parents=True)
        shutil.copy(ROOT / "start.sh", repo / "start.sh")
        if with_aqe:
            (root / "agentic-qe").mkdir()
        stub = root / "bin"
        stub.mkdir()
        docker = stub / "docker"
        docker.write_text(
            '#!/bin/sh\necho "docker $*" >> "$STUB_LOG"\n'
            'case "$*" in *tumult.yml\\ config)\n'
            '  echo "      TUMULT_DAEMON_URL: \\"$TUMULT_MCP_DAEMON_URL\\"" ;;\nesac\n'
        )
        docker.chmod(0o755)
        log = root / "calls.log"
        log.write_text("")
        result = subprocess.run(
            ["sh", str(repo / "start.sh"), *args],
            env={
                **os.environ,
                "PATH": f"{stub}:{os.environ['PATH']}",
                "STUB_LOG": str(log),
                "TUMULT_MCP_DAEMON_URL": daemon,
            },
            capture_output=True,
            text=True,
            timeout=10,
        )
        return result, log.read_text()


class LabTests(unittest.TestCase):
    def test_the_mcp_server_starts_only_with_a_daemon_that_says_who_calls(self):
        result, calls = run_start("tumult", daemon="")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn(" up -d", calls)
        for words in ("TUMULT_MCP_DAEMON_URL=", "docs/guides/mcp-guide.md"):
            self.assertIn(words, result.stdout)
        result, calls = run_start("tumult")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("docker-compose.tumult.yml up -d", calls)

    def test_start_all_without_a_daemon_starts_the_rest_and_says_what_it_left_out(self):
        result, calls = run_start("all", with_aqe=True, daemon="")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("docker-compose.observability.yml up -d", calls)
        # Agentic QE calls the MCP server, so it has nothing to call.
        for name in ("tumult", "aqe"):
            self.assertNotIn(f"docker-compose.{name}.yml up -d", calls)
        self.assertIn("Skipping the MCP server", result.stdout)
        self.assertNotIn("Tumult MCP:", result.stdout)

    def test_start_all_without_agentic_qe_starts_the_rest_and_says_it_is_ready(self):
        result, calls = run_start("all")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("docker-compose.tumult.yml up -d", calls)
        self.assertNotIn("docker-compose.aqe.yml", calls)
        self.assertIn("Skipping Agentic QE", result.stdout)
        self.assertIn("Full stack ready", result.stdout)

    def test_start_all_with_agentic_qe_starts_it_too(self):
        result, calls = run_start("all", with_aqe=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("docker-compose.aqe.yml up -d", calls)

    def test_start_names_every_command_it_takes(self):
        result, _ = run_start("nonsense")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("status", result.stdout.split("The bundles:", 1)[1])
        self.assertIn("./start.sh status", (ROOT / "start.sh").read_text())

    def test_lab_collector_has_no_health_check_its_image_cannot_run(self):
        # The collector-contrib image has no shell, wget or curl.
        compose = (ROOT / "docker/docker-compose.observability.yml").read_text()
        collector = service(compose, "tumult-collector")
        self.assertNotRegex(collector, re.compile(r"^    healthcheck:", re.M))

    def test_lab_bundles_send_spans_to_the_collector_of_the_observe_bundle(self):
        compose = (ROOT / "docker/docker-compose.observability.yml").read_text()
        service(compose, "tumult-collector")
        for name in ("docker-compose.tumult.yml", "docker-compose.aqe.yml"):
            text = (ROOT / "docker" / name).read_text()
            endpoint = re.search(r"OTEL_EXPORTER_OTLP_ENDPOINT: (.+)", text)[1]
            with self.subTest(compose=name):
                self.assertIn("http://tumult-collector:4317", endpoint)

    def test_make_down_stops_and_keeps_the_data(self):
        makefile = (ROOT / "Makefile").read_text()
        down = re.search(r"^down:.*\n((?:\t.*\n)*)", makefile, re.M)[1]
        self.assertNotIn(" -v", down)
        self.assertNotIn("--volumes", down)

    def test_one_dashboard_import_script_and_the_docs_name_it(self):
        scripts = sorted(
            str(path.relative_to(ROOT))
            for path in (ROOT / "docker/signoz").rglob("import-dashboards.sh")
        )
        self.assertEqual(scripts, ["docker/signoz/dashboards/import-dashboards.sh"])
        readme = (ROOT / "docker/signoz/README.md").read_text()
        self.assertIn("dashboards/import-dashboards.sh", readme)
        self.assertIn("SIGNOZ_EMAIL", readme)

    def test_dashboard_import_signs_in_and_sends_every_dashboard(self):
        result, requests = import_dashboards()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        # SigNoz names the organisation of the account, and signs in to it.
        self.assertEqual(
            [body for path, _, body in requests if path == SIGN_IN],
            [{"email": "you+1@example.com", "password": GOOD, "orgId": "org-1"}],
        )
        sent = [r for r in requests if r[0] == "/api/v2/dashboards"]
        self.assertEqual({token for _, token, _ in sent}, {"Bearer token-v2"})
        files = [json.loads(path.read_text()) for path in sorted(DASHBOARDS)]
        self.assertEqual([body for _, _, body in sent], files)
        self.assertIn(f"Done: {len(files)} imported, 0 there already", result.stdout)
        self.assertNotIn(GOOD, result.stdout + result.stderr)

    def test_dashboard_import_uses_no_route_that_signoz_dropped(self):
        # A route that SigNoz dropped answers 200 with its web page.
        _, requests = import_dashboards()
        self.assertEqual(
            {path for path, _, _ in requests},
            {
                "/api/v2/sessions/context?email=you%2B1%40example.com&ref=URL",
                SIGN_IN,
                "/api/v2/dashboards",
            },
        )

    def test_dashboard_import_keeps_a_dashboard_that_is_there(self):
        result, _ = import_dashboards("known")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(
            f"Done: 0 imported, {len(DASHBOARDS)} there already, 0 failed.",
            result.stdout,
        )

    def test_dashboard_import_stops_on_a_refused_sign_in(self):
        result, requests = import_dashboards(password="wrong")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid email or password", result.stderr)
        self.assertIn("make dashboards", result.stderr)
        self.assertFalse([r for r in requests if r[0] == "/api/v2/dashboards"])

    def test_dashboard_import_fails_when_signoz_answers_with_its_web_page(self):
        # As an older or a newer SigNoz does for a route it does not have,
        # with HTTP 200.
        result, requests = import_dashboards("page")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("web page", result.stderr)
        self.assertNotIn("<!doctype", result.stderr)
        result, _ = import_dashboards("page for dashboards")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"{len(DASHBOARDS)} failed", result.stdout)

    def test_dashboard_import_uses_the_account_of_the_bundle_by_default(self):
        compose = (ROOT / "docker/docker-compose.observability.yml").read_text()
        script = (ROOT / "docker/signoz/dashboards/import-dashboards.sh").read_text()
        for name in ("SIGNOZ_EMAIL", "SIGNOZ_PASSWORD"):
            with self.subTest(setting=name):
                given = re.search(rf"\$\{{{name}:-([^}}]+)\}}", compose)[1]
                self.assertIn(f'export {name}="${{{name}:-{given}}}"', script)

    def test_make_dashboards_signs_in_with_the_account_of_env(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            shutil.copy(ROOT / "Makefile", root)
            script = root / "docker/signoz/dashboards/import-dashboards.sh"
            script.parent.mkdir(parents=True)
            script.write_text('echo "$SIGNOZ_EMAIL $SIGNOZ_PASSWORD"\n')
            (root / "scripts/proof").mkdir(parents=True)
            shutil.copy(ROOT / "scripts/proof/ports.py", root / "scripts/proof")
            (root / ".env").write_text(
                "SIGNOZ_EMAIL=a@b.test\nSIGNOZ_PASSWORD=Of-env-1\n"
            )
            for env, seen in (
                ({}, "a@b.test Of-env-1\n"),
                ({"SIGNOZ_PASSWORD": "Of-shell-1"}, "a@b.test Of-shell-1\n"),
            ):
                with self.subTest(env=env):
                    done = subprocess.run(
                        ["make", "-s", "dashboards"],
                        cwd=root,
                        env={**caller_env(), **env},
                        capture_output=True,
                        text=True,
                        timeout=30,
                    )
                    self.assertIn(seen, done.stdout, done.stderr)

    def test_the_percentile_panels_ask_for_the_buckets_of_a_histogram(self):
        # SigNoz keeps a histogram as NAME.bucket, .sum and .count, and has
        # no metric of the bare name. The quantile is the aggregation over
        # the buckets.
        metrics = (ROOT / "tumult-otel/src/metrics.rs").read_text()
        names = set(re.findall(r'f64_histogram\("([^"]+)"\)', metrics))
        self.assertIn("tumult.action.duration", names)
        asked = 0
        for path in DASHBOARDS:
            for found in dashboard_aggregations(json.loads(path.read_text())):
                name = found["metricName"]
                with self.subTest(dashboard=path.stem, metric=name):
                    self.assertNotIn(name, names)
                    if name.removesuffix(".bucket") in names:
                        self.assertRegex(found["spaceAggregation"], r"^p\d+$")
                        self.assertEqual(found.get("timeAggregation", ""), "")
                        asked += 1
        self.assertGreater(asked, 5)

    def test_a_read_key_belongs_to_a_viewer_and_is_all_that_goes_to_stdout(self):
        result, asked = read_key()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "the-new-key\n")
        self.assertEqual(
            [(method, path) for method, path, _ in asked if "sessions" not in path],
            [
                ("GET", "/api/v1/roles"),
                ("GET", "/api/v1/service_accounts?limit=100"),
                ("POST", "/api/v1/service_accounts"),
                ("POST", "/api/v1/service_account_roles"),
                ("POST", "/api/v1/service_accounts/sa-1/keys"),
            ],
        )
        bodies = [
            body for method, path, body in asked if "service_acc" in path and body
        ]
        self.assertEqual(bodies[0], {"name": "tumult-reader"})
        self.assertEqual(bodies[1], {"serviceAccountId": "sa-1", "roleId": "r-viewer"})
        self.assertEqual(bodies[2]["expiresAt"], 0)

    def test_a_second_read_key_is_of_the_account_that_is_there(self):
        result, asked = read_key(account=True)
        self.assertEqual(result.stdout, "the-new-key\n", result.stderr)
        self.assertNotIn(
            ("POST", "/api/v1/service_accounts"), [(m, p) for m, p, _ in asked]
        )

    def test_no_read_key_says_why_and_prints_nothing_on_stdout(self):
        for options, words in (
            ({"password": "wrong"}, "the sign-in did not work"),
            ({"roles": ["signoz-admin"]}, "it has no role signoz-viewer"),
            ({"refuses": "/keys"}, "it made no key (HTTP 403: no right)"),
            ({"refuses": "account_roles"}, "the account got no role"),
        ):
            with self.subTest(words=words):
                result, _ = read_key(**options)
                self.assertEqual(result.returncode, 1)
                self.assertEqual(result.stdout, "")
                self.assertIn(words, result.stderr)
                self.assertNotIn(GOOD, result.stderr)

    def test_a_check_of_a_read_key_asks_signoz_who_it_is(self):
        for key, code in (("the-new-key", 0), ("an-old-key", 1), ("", 1)):
            with self.subTest(key=key):
                result, asked = read_key(args=["--check"], given=key + "\n")
                self.assertEqual(result.returncode, code, result.stderr)
                self.assertEqual(result.stdout, "")
                paths = [path for _, path, _ in asked]
                self.assertEqual(paths, ["/api/v1/service_accounts/me"])

    def test_the_connectors_file_of_the_demo_follows_signoz_and_its_ports(self):
        import tomllib

        script = (ROOT / "docker/signoz/with-connectors.sh").read_text()
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / "connectors.toml"
            copy = Path(directory) / "with-connectors.sh"
            copy.write_text(script.replace("/data/", f"{directory}/"))

            def start(**env):
                shown = 'echo "$TUMULT_CONNECTORS_FILE"'
                done = subprocess.run(
                    ["sh", str(copy), "sh", "-c", shown],
                    env={"PATH": os.environ["PATH"], **env},
                    capture_output=True,
                    text=True,
                    check=True,
                )
                self.assertEqual(done.stdout, f"{file}\n")
                self.assertEqual(file.stat().st_mode & 0o777, 0o600)
                return tomllib.loads(file.read_text()).get("connector", [])

            [plain] = start()
            self.assertEqual(plain["url"], "http://signoz:8080")
            self.assertEqual(plain["browser_url"], "http://localhost:3301")
            self.assertTrue(plain["write_back"])
            [moved] = start(SIGNOZ_PORT="9301", KRONIKA_HOST_HTTP_PORT="24318")
            self.assertEqual(moved["browser_url"], "http://localhost:9301")
            self.assertEqual(moved["kronika_url"], "http://localhost:24318")
            self.assertEqual(start(SIGNOZ="0"), [])
            # The stand-in for Dynatrace: off, but with its profile.
            for profiles in ("forecast", "not-dynatrace-stand-in"):
                self.assertEqual(start(SIGNOZ="0", COMPOSE_PROFILES=profiles), [])
            [tool, other] = start(COMPOSE_PROFILES="forecast,dynatrace-stand-in")
            self.assertEqual(tool, plain)
            [alone] = start(SIGNOZ="0", COMPOSE_PROFILES="dynatrace-stand-in")
            self.assertEqual(alone, other)
            self.assertEqual(other["name"], "dynatrace-stand-in")
            self.assertEqual(other["kind"], "dynatrace")
            self.assertEqual(other["url"], "http://dynatrace-stand-in:8080")
            self.assertTrue(other["write_back"])
            # The script writes the tokens that the stand-in knows.
            stand_in = (ROOT / "docker/dynatrace-stand-in/server.py").read_text()
            for field, name in (
                ("key_file", "READ_TOKEN"),
                ("write_key_file", "EVENTS_TOKEN"),
            ):
                key = Path(other[field])
                self.assertEqual(key.stat().st_mode & 0o777, 0o600)
                self.assertIn(f'{name} = "{key.read_text().strip()}"', stand_in)
            # The stand-ins for the incident tools: off, but with their profile.
            for profiles in ("forecast", "not-incident-stand-ins"):
                self.assertEqual(start(SIGNOZ="0", COMPOSE_PROFILES=profiles), [])
            [tool, *both] = start(COMPOSE_PROFILES="forecast,incident-stand-ins")
            self.assertEqual(tool, plain)
            self.assertEqual(
                start(SIGNOZ="0", COMPOSE_PROFILES="incident-stand-ins"), both
            )
            stand_ins = (ROOT / "docker/incident-stand-ins/server.py").read_text()
            for one, name, kind, key_name in (
                (both[0], "pagerduty-stand-in", "pagerduty", "PAGERDUTY_KEY"),
                (both[1], "incident-io-stand-in", "incident_io", "INCIDENT_IO_KEY"),
            ):
                self.assertEqual((one["name"], one["kind"]), (name, kind))
                self.assertEqual(one["url"], "http://incident-stand-ins:8080")
                self.assertEqual(one["read"], ["incidents"])
                self.assertNotIn("write_back", one)
                # The script writes the key that the stand-in knows.
                key = Path(one["key_file"])
                self.assertEqual(key.stat().st_mode & 0o777, 0o600)
                self.assertIn(f'{key_name} = "{key.read_text().strip()}"', stand_ins)
            # With both profiles, each stand-in has its connectors.
            names = [
                one["name"]
                for one in start(
                    SIGNOZ="0", COMPOSE_PROFILES="dynatrace-stand-in,incident-stand-ins"
                )
            ]
            self.assertEqual(names, [other["name"], *(one["name"] for one in both)])
        # The launcher writes the key where the file says it is.
        key_file = plain["key_file"].replace(f"{directory}/", "/data/")
        self.assertIn(key_file, LAUNCHER.read_text())
        labs = service(LABS.read_text(), "tumultd")
        self.assertIn('command: ["sh", "/signoz/with-connectors.sh", "tumultd"]', labs)
        for name in (
            "SIGNOZ",
            "SIGNOZ_PORT",
            "COMPOSE_PROFILES",
            "KRONIKA_HOST_HTTP_PORT",
        ):
            self.assertRegex(labs, rf"\n      {name}: \$\{{{name}:-")

    def test_every_dashboard_has_the_schema_and_a_name_of_its_own(self):
        for path in DASHBOARDS:
            with self.subTest(dashboard=path.stem):
                board = json.loads(path.read_text())
                self.assertEqual(board["schemaVersion"], "v6")
                self.assertEqual(board["name"], path.stem)
                self.assertLessEqual(len(board["tags"]), 10)
                panels = {f"#/spec/panels/{key}" for key in board["spec"]["panels"]}
                placed = {
                    item["content"]["$ref"]
                    for layout in board["spec"]["layouts"]
                    for item in layout["spec"]["items"]
                }
                self.assertEqual(placed, panels)


def read_key(
    account=False,
    password=None,
    roles=("signoz-admin", "signoz-viewer"),
    refuses=None,
    args=(),
    given="",
):
    """Run docker/signoz/read-key.sh against a stand-in SigNoz on 127.0.0.1.
    `account` says that it has the service account already, and it answers
    403 to a route that ends in or holds `refuses`. Returns the result, and
    each request as its method, path and body."""
    asked = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            self.answered("GET", None)

        def do_POST(self):
            length = int(self.headers.get("Content-Length", 0))
            self.answered("POST", json.loads(self.rfile.read(length)))

        def answered(self, method, body):
            asked.append((method, self.path, body))
            code, data = self.reply(method, body)
            status = "success" if code < 300 else "error"
            answer = {"status": status, "data": data}
            if code >= 300:
                answer = {"status": status, "error": {"message": data}}
            text = json.dumps(answer).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(text)))
            self.end_headers()
            self.wfile.write(text)

        def reply(self, method, body):
            path = self.path.split("?")[0]
            if path == "/api/v2/sessions/context":
                return 200, {"orgs": [{"id": "org-1"}]}
            if path == SIGN_IN:
                if body["password"] != GOOD:
                    return 401, "invalid email or password"
                return 200, {"accessToken": "token-v2"}
            if path == "/api/v1/service_accounts/me":
                known = self.headers.get("SIGNOZ-API-KEY") == "the-new-key"
                return (200, {"name": "tumult-reader"}) if known else (401, "no")
            if self.headers.get("Authorization") != "Bearer token-v2":
                return 401, "unauthenticated"
            if refuses and refuses in path:
                return 403, "no right"
            if (method, path) == ("GET", "/api/v1/roles"):
                return 200, [
                    {"id": f"r-{role.split('-')[1]}", "name": role} for role in roles
                ]
            if (method, path) == ("GET", "/api/v1/service_accounts"):
                held = [{"id": "sa-1", "name": "tumult-reader"}] if account else []
                return 200, {"serviceAccounts": held, "total": len(held)}
            if path == "/api/v1/service_accounts":
                return 201, {"id": "sa-1"}
            if path == "/api/v1/service_account_roles":
                return (409, "it has the role") if account else (201, {"id": "x"})
            if path == "/api/v1/service_accounts/sa-1/keys":
                return 201, {"id": "k-1", "key": "the-new-key"}
            return 404, "no such route"

        def log_message(self, *_args):
            pass

    server = HTTPServer(("127.0.0.1", 0), Handler)
    Thread(target=server.serve_forever, daemon=True).start()
    try:
        script = str(ROOT / "docker/signoz/read-key.sh")
        result = subprocess.run(
            ["bash", script, *args, f"http://127.0.0.1:{server.server_port}"],
            env={
                **os.environ,
                "NO_PROXY": "127.0.0.1",
                "no_proxy": "127.0.0.1",
                "SIGNOZ_EMAIL": "you+1@example.com",
                "SIGNOZ_PASSWORD": password or GOOD,
            },
            input=given,
            capture_output=True,
            text=True,
            timeout=60,
        )
    finally:
        server.shutdown()
        server.server_close()
    return result, asked


def dashboard_aggregations(board):
    """Each metric that a panel of a SigNoz dashboard asks for."""
    for panel in board["spec"]["panels"].values():
        for query in panel["spec"]["queries"]:
            plugin = query["spec"]["plugin"]
            parts = [plugin["spec"]]
            if plugin["kind"] == "signoz/CompositeQuery":
                parts = [part["spec"] for part in plugin["spec"]["queries"]]
            for part in parts:
                for found in part.get("aggregations") or []:
                    if "metricName" in found:
                        yield found


DASHBOARDS = sorted((ROOT / "docker/signoz/dashboards").glob("*.json"))
PAGE = b"<!doctype html><html><body>SigNoz</body></html>"
SIGN_IN = "/api/v2/sessions/email_password"
GOOD = 'a "quoted" pass'


def import_dashboards(signoz="new", password=GOOD):
    """Run the import against a stand-in SigNoz on 127.0.0.1, with the
    routes and answers of version 0.157. `signoz` is "new", "known" (it has
    every dashboard), "page" (it knows no route) or "page for dashboards".
    A route it does not have answers 200 with the web page, as SigNoz does.
    Returns the result, and each request as its path, token and body."""
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            site = f"http://127.0.0.1:{self.server.server_port}"
            requests.append((self.path.replace(site, "URL"), None, None))
            if signoz == "page" or not self.path.startswith("/api/v2/sessions/context"):
                self.answer(200, None)
                return
            orgs = [{"id": "org-1", "name": "default"}]
            self.answer(200, {"status": "success", "data": {"orgs": orgs}})

        def do_POST(self):
            length = int(self.headers.get("Content-Length", 0))
            body = json.loads(self.rfile.read(length))
            token = self.headers.get("Authorization")
            requests.append((self.path, token, body))
            if self.path == SIGN_IN:
                self.sign_in(body)
            elif self.path == "/api/v2/dashboards" and signoz != "page for dashboards":
                self.dashboard(token)
            else:
                self.answer(200, None)

        def sign_in(self, body):
            if body["password"] != GOOD:
                self.refuse(401, "invalid email or password")
                return
            self.answer(200, {"status": "success", "data": {"accessToken": "token-v2"}})

        def dashboard(self, token):
            if token != "Bearer token-v2":
                self.refuse(401, "unauthenticated")
            elif signoz == "known":
                self.refuse(409, "a dashboard with this name exists")
            else:
                self.answer(201, {"status": "success", "data": {"id": "d-1"}})

        def refuse(self, code, message):
            error = {"code": "refused", "message": message}
            self.answer(code, {"status": "error", "error": error})

        def answer(self, code, payload):
            data = PAGE if payload is None else json.dumps(payload).encode()
            kind = "text/html" if payload is None else "application/json"
            self.send_response(code)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_args):
            pass

    server = HTTPServer(("127.0.0.1", 0), Handler)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        result = subprocess.run(
            [
                "bash",
                str(ROOT / "docker/signoz/dashboards/import-dashboards.sh"),
                f"http://127.0.0.1:{server.server_port}",
            ],
            env={
                **os.environ,
                "NO_PROXY": "127.0.0.1",
                "no_proxy": "127.0.0.1",
                "SIGNOZ_EMAIL": "you+1@example.com",
                "SIGNOZ_PASSWORD": password,
            },
            capture_output=True,
            text=True,
            timeout=60,
        )
    finally:
        server.shutdown()
        server.server_close()
    return result, requests


class GrafanaStackTests(unittest.TestCase):
    """docker/docker-compose.grafana-full.yml: the images, the service map
    and what the dashboards ask for."""

    PROVISIONING = ROOT / "docker/grafana/provisioning"

    def test_the_grafana_of_the_old_classic_profile_is_gone(self):
        # Grafana 10 and Jaeger 1 get no fixes any more.
        for path in [*(ROOT / "docker").glob("*.yml"), ROOT / "Makefile"]:
            with self.subTest(file=path.name):
                self.assertNotIn("classic", path.read_text())

    def test_tempo_counts_the_calls_that_the_service_map_shows(self):
        tempo = (ROOT / "docker/grafana-full/tempo.yaml").read_text()
        self.assertRegex(tempo, r"processors: \[.*\bservice-graphs\b.*\]")
        written = re.search(r"remote_write:\n\s+- url: (\S+)", tempo)[1]
        self.assertEqual(written, "http://mimir:9009/api/v1/push")
        sources = (self.PROVISIONING / "datasources/grafana-full.yml").read_text()
        self.assertRegex(sources, r"serviceMap:\n\s+datasourceUid: tumult-mimir\n")

    def test_tempo_has_no_part_that_tempo_3_dropped(self):
        tempo = (ROOT / "docker/grafana-full/tempo.yaml").read_text()
        self.assertNotRegex(tempo, re.compile(r"^(?:ingester|compactor):", re.M))

    def test_each_panel_asks_a_data_source_that_grafana_has(self):
        sources = "".join(
            path.read_text()
            for path in (self.PROVISIONING / "datasources").glob("*.yml")
        )
        known = set(re.findall(r"^    uid: (\S+)$", sources, re.M))
        boards = list((self.PROVISIONING / "dashboards/json").glob("*.json"))
        self.assertTrue(boards)
        asked = set()
        for path in boards:
            for panel in json.loads(path.read_text())["panels"]:
                for query in panel["targets"]:
                    with self.subTest(dashboard=path.stem, panel=panel["title"]):
                        self.assertIn(query["datasource"]["uid"], known)
                        asked.add(query.get("queryType"))
        self.assertIn("serviceMap", asked)

    def test_no_collector_gives_every_service_the_name_of_tumult(self):
        # `upsert` replaces the name that a service gives itself.
        for path in (ROOT / "collector").glob("*.yaml"):
            named = re.findall(
                r"key: service\.name\n\s+value: \S+\n\s+action: (\w+)", path.read_text()
            )
            with self.subTest(file=path.name):
                self.assertLessEqual(set(named), {"insert"})

    def test_each_image_of_the_observability_stacks_is_pinned_by_digest(self):
        for name in (
            "docker/docker-compose.grafana-full.yml",
            "docker/docker-compose.observability.yml",
            "docker/docker-compose.kronika-collector.yml",
            "collector/docker-compose.yaml",
        ):
            images = re.findall(r"^    image: (\S+)$", (ROOT / name).read_text(), re.M)
            self.assertTrue(images, name)
            for image in images:
                with self.subTest(file=name, image=image):
                    self.assertRegex(image, r":v?\d+\.\d+\.\d+@sha256:[0-9a-f]{64}$")


class LabDocsTests(unittest.TestCase):
    def test_first_experiment_starts_the_dependency_again_after_a_passing_run(self):
        page = (ROOT / "docs/get-started/first-experiment.md").read_text()
        runs = re.findall(r"^tumult run my-experiment\.toon(.*)$", page, re.M)
        real = [run for run in runs if "--dry-run" not in run]
        self.assertTrue(real)
        for run in real:
            self.assertIn("--rollback-strategy always", run)

    def test_lab_readme_runs_no_demo_stack_example(self):
        readme = (ROOT / "docker/README.md").read_text()
        self.assertNotIn("tumult run examples/postgres-failover.toon", readme)

    def test_kronika_setup_names_the_password_and_the_value_rules(self):
        for name in ("docs/get-started/other-ways-to-run.md", ".env.example"):
            text = (ROOT / name).read_text()
            with self.subTest(file=name):
                self.assertIn("DEMO_PASSWORD", text)
                self.assertIn("20 characters", text)


# The test targets that install.sh starts with `make up-targets`.
TARGETS = ROOT / "docker/docker-compose.yml"
STACK_TABLE = "| Service | What it is for | Address | Memory limit | Measured use |"
TARGETS_TABLE = "| Service | What it is for | Port | Memory limit |"


# What scripts/proof/memory/measure.sh writes in the column Measured use: a
# size, or why a service has none. Before a release, the column says when
# it is measured.
def measured_cell():
    spec = importlib.util.spec_from_file_location(
        "measure", ROOT / "scripts/proof/memory/measure.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.CELL


MEASURED = measured_cell()


def readme_section(title):
    """The text of one `##` section of the README."""
    text = (ROOT / "README.md").read_text()
    match = re.search(rf"^## {re.escape(title)}\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    assert match, f"no section {title} in the README"
    return match[1]


def table_rows(text, header):
    """The cells of each row of the table that starts with `header`, by the
    name of the service in its first cell."""
    rows = {}
    for line in text[text.index(header) :].splitlines()[2:]:
        if not line.startswith("|"):
            break
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        rows[re.fullmatch(r"`([\w-]+)`", cells[0])[1]] = cells
    return rows


def readme_mib(cell):
    """A memory limit of the README in MiB, or None for `none`."""
    if cell == "none":
        return None
    found = re.fullmatch(r"(\d+(?:\.\d+)?) (MB|GB)", cell)
    assert found, f"not a memory limit: {cell}"
    return round(float(found[1]) * (1024 if found[2] == "GB" else 1))


def readme_ports(cell):
    """The address and port of each port an address cell of the README
    names; the address is None for a port alone."""
    found = re.findall(r"`(?:(\d+\.\d+\.\d+\.\d+):)?(\d+)`", cell)
    return {(host or None, int(port)) for host, port in found}


def gb(mib):
    """MiB as the README writes them in GB: one decimal, none when whole."""
    return f"{mib / 1024:.1f}".removesuffix(".0")


class ReadmeServicesTests(unittest.TestCase):
    """The README says what the install starts: each service with what it is
    for, its address and its memory limit, the memory budget, the opt-outs,
    and how to stop and reset. The tables follow the compose files."""

    def setUp(self):
        self.section = readme_section("What the install starts")

    def test_the_readme_lists_every_service_of_the_stack_with_its_address_and_limit(
        self,
    ):
        rows = table_rows(self.section, STACK_TABLE)
        services = stack_services()
        self.assertEqual(sorted(rows), sorted(services))
        for name, block in services.items():
            cells = rows[name]
            with self.subTest(service=name):
                self.assertEqual(readme_ports(cells[2]), host_ports(block))
                self.assertEqual(readme_mib(cells[3]), memory_mib(block))
                # A service that a profile holds back says how to start it.
                profiled = "    profiles:" in block
                self.assertEqual("`COMPOSE_PROFILES=" in cells[1], profiled)

    def test_the_readme_lists_the_test_targets_of_the_install(self):
        rows = table_rows(self.section, TARGETS_TABLE)
        text = TARGETS.read_text()
        names = service_names(text)
        self.assertEqual(sorted(rows), sorted(names))
        for name in names:
            block = service(text, name)
            with self.subTest(service=name):
                self.assertEqual(readme_ports(rows[name][2]), host_ports(block))
                self.assertEqual(readme_mib(rows[name][3]), memory_mib(block))

    def test_the_readme_states_the_memory_budget_of_the_limits(self):
        limits = stack_limits()
        total = sum(mib for mib, profiled in limits.values() if not profiled)
        signoz = signoz_limits()
        text = " ".join(self.section.split())
        self.assertIn(
            f"The memory limits add up to {gb(total)} GB, "
            f"{gb(signoz)} GB of it for SigNoz.",
            text,
        )
        self.assertIn(f"With `SIGNOZ=0` they add up to {gb(total - signoz)} GB.", text)
        self.assertIn("These are limits, not what the stack uses.", text)

    def test_the_readme_has_the_measured_use_of_each_service_and_in_all(self):
        rows = table_rows(self.section, STACK_TABLE)
        for name, cells in rows.items():
            with self.subTest(service=name):
                self.assertEqual(len(cells), 5)
                self.assertRegex(cells[4], rf"^(?:{MEASURED.pattern})$")
        text = " ".join(self.section.split())
        total = re.search(r"Measured use in all: (.+?)\.(?: |$)", text)
        self.assertTrue(total, "no line Measured use in all")
        self.assertRegex(total[1], rf"^(?:{MEASURED.pattern})$")
        self.assertIn("scripts/proof/memory/measure.sh", text)

    def test_the_readme_names_the_opt_outs_and_how_to_stop_and_reset(self):
        for words in (
            "`SIGNOZ=0",
            "`TUMULT_SKIP_DEMO=1",
            "make demo-stop",
            "make demo-reset",
            "make demo-down",
            "make lab-reset LAB=",
            "DEMO_PASSWORD",
        ):
            with self.subTest(words=words):
                self.assertIn(words, self.section)

    def test_the_readme_says_when_the_images_are_pulled_and_what_helps_a_slow_network(
        self,
    ):
        text = " ".join(self.section.split())
        for words in (
            "### Pulled or built",
            "`TUMULT_BUILD=1 make demo`",
            "`linux/amd64` and `linux/arm64`",
            "Apple silicon",
            "### A slow or blocked network",
            "over HTTPS",
            "stalls for 30 seconds",
            "Settings > Resources > Proxies",
        ):
            with self.subTest(words=words):
                self.assertIn(words, text)


def workflow_step(workflow, name):
    """The `run: |` block of the step `name` of a workflow, as bash runs it."""
    text = (ROOT / ".github/workflows" / workflow).read_text()
    match = re.search(
        rf"^      - name: {re.escape(name)}\n(?:        (?!run:).*\n)*"
        r"        run: \|\n((?:          .*\n)+)",
        text,
        re.M,
    )
    assert match, f"no step {name} in {workflow}"
    return textwrap.dedent(match[1])


def step_names(workflow, job):
    text = (ROOT / ".github/workflows" / workflow).read_text()
    body = re.search(rf"^  {job}:\n(.*?)(?=^  \S|\Z)", text, re.M | re.S)[1]
    return re.findall(r"^      - name: (.+)$", body, re.M)


def run_bash(script, cwd, env):
    # The default shell of a step on a Linux runner.
    return subprocess.run(
        ["bash", "--noprofile", "--norc", "-eo", "pipefail", "-c", script],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        check=False,
    )


def pinned_tumult():
    text = (ROOT / "chaos-lab/scripts/install_tumult.py").read_text()
    return re.search(r'^VERSION = "([^"]+)"$', text, re.M)[1]


# A stand-in for docker in the chaos lab job: `docker compose cp SRC DEST`
# writes DEST, a tumult that prints the version of STUB_TUMULT.
STUB_COMPOSE_CP = """#!/bin/sh
echo "$*" >> "$STUB_LOG"
printf '#!/bin/sh\\necho tumult %s\\n' "$STUB_TUMULT" > "$4"
chmod +x "$4"
"""


class ChaosLabLiveJobTests(unittest.TestCase):
    STEP = "Check that the lab runs the pinned Tumult"

    def run_step(self, version, own=None):
        with tempfile.TemporaryDirectory() as folder:
            lab = Path(folder)
            (lab / "scripts").mkdir()
            shutil.copy(ROOT / "chaos-lab/scripts/install_tumult.py", lab / "scripts")
            (lab / "stub").mkdir()
            docker = lab / "stub/docker"
            docker.write_text(STUB_COMPOSE_CP)
            docker.chmod(0o755)
            env = dict(
                os.environ,
                PATH=f"{lab / 'stub'}:{os.environ['PATH']}",
                STUB_LOG=str(lab / "docker.log"),
                STUB_TUMULT=version,
            )
            if own:
                env["TUMULT_OF_THE_TREE"] = own
            done = run_bash(workflow_step("chaos-lab.yml", self.STEP), lab, env)
            calls = (lab / "docker.log").read_text().splitlines()
            copied = (lab / ".lab/tumult").is_file()
        return done, calls, copied

    def test_it_passes_when_the_lab_runs_the_pinned_tumult(self):
        done, calls, copied = self.run_step(pinned_tumult())
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(calls, ["compose cp lab:/usr/local/bin/tumult .lab/tumult"])
        self.assertTrue(copied)

    def test_it_fails_when_the_lab_runs_another_tumult(self):
        done, _, _ = self.run_step("2.22.0")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn(f"not Tumult {pinned_tumult()}", done.stdout)

    def test_a_tree_after_the_pinned_release_tests_the_lab_with_its_own_tumult(self):
        done, _, _ = self.run_step("9.9.9", own="9.9.9")
        self.assertEqual(done.returncode, 0, done.stderr)
        done, _, _ = self.run_step(pinned_tumult(), own="9.9.9")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("not Tumult 9.9.9", done.stdout)

    def test_the_tests_of_the_lab_use_the_tumult_it_checked(self):
        names = step_names("chaos-lab.yml", "lab")
        tests = "Run quality and real Tumult tests"
        self.assertLess(names.index(self.STEP), names.index(tests))
        self.assertIn(
            'export TUMULT_TEST_BIN="$PWD/.lab/tumult"',
            workflow_step("chaos-lab.yml", tests),
        )


# The bundle of a release tag v9.9.9.
BUNDLE = "tumult-chaos-lab-v9.9.9"


def write_archive(folder, machine, size=None):
    """The archive of tumult v9.9.9 for machine, with programs that hold its
    name. With a size, tumult has that many bytes."""
    name = f"tumult-v9.9.9-{machine}-unknown-linux-musl"
    path = folder / f"{name}.tar.gz"
    with tarfile.open(path, "w:gz", compresslevel=1) as archive:
        for program in ("tumult-net-proxyd", "tumult"):
            member = tarfile.TarInfo(f"{name}/{program}")
            member.size = len(machine)
            if size and program == "tumult":
                member.size = size
                with open("/dev/zero", "rb") as zeros:
                    archive.addfile(member, zeros)
                continue
            archive.addfile(member, io.BytesIO(machine.encode()))


def build_bundle(folder):
    """Run the bundle step of release.yml in folder, as for a tag v9.9.9."""
    git_dir = subprocess.run(
        ["git", "-C", str(ROOT), "rev-parse", "--absolute-git-dir"],
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    (folder / "release").mkdir()
    for machine in ("x86_64", "aarch64"):
        write_archive(folder / "release", machine)
    (folder / "scripts").mkdir()
    shutil.copy(ROOT / "scripts/pin-lab.py", folder / "scripts")
    env = dict(os.environ, GITHUB_REF="refs/tags/v9.9.9", GIT_DIR=git_dir)
    done = run_bash(workflow_step("release.yml", "Bundle the chaos lab"), folder, env)
    assert done.returncode == 0, done.stderr
    return folder / "release"


class ChaosLabBundleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.folder = tempfile.TemporaryDirectory()
        release = build_bundle(Path(cls.folder.name))
        cls.files = sorted(path.name for path in release.glob("tumult-chaos-lab-*"))
        with tarfile.open(release / f"{BUNDLE}.tar.gz") as archive:
            cls.tar = {member.name: member for member in archive.getmembers()}
            cls.unpacked = Path(cls.folder.name) / "unpacked"
            archive.extractall(cls.unpacked, filter="data")
        with zipfile.ZipFile(release / f"{BUNDLE}.zip") as archive:
            cls.zip = {info.filename: info for info in archive.infolist()}

    @classmethod
    def tearDownClass(cls):
        cls.folder.cleanup()

    def test_the_lab_of_a_release_runs_the_tumult_of_that_release(self):
        """Its lessons may use a tool that no earlier release has."""
        path = f"{BUNDLE}/chaos-lab/scripts/install_tumult.py"
        text = (Path(self.folder.name) / "unpacked" / path).read_text()
        self.assertIn('VERSION = "9.9.9"\n', text)
        for machine in ("x86_64", "aarch64"):
            name = f"tumult-v9.9.9-{machine}-unknown-linux-musl.tar.gz"
            data = (Path(self.folder.name) / "release" / name).read_bytes()
            checksum = hashlib.sha256(data).hexdigest()
            self.assertRegex(text, rf'"{machine}",\s+"{checksum}"')
        with zipfile.ZipFile(
            Path(self.folder.name) / "release" / f"{BUNDLE}.zip"
        ) as archive:
            self.assertEqual(archive.read(path).decode(), text)

    def test_a_release_whose_lab_can_not_take_its_tumult_stops(self):
        """The lab of 3.1.2 refused its own Tumult: it had grown past a limit."""
        for size, passes in ((209_134_312, True), (500_000_001, False)):
            with self.subTest(size=size), tempfile.TemporaryDirectory() as folder:
                folder = Path(folder)
                write_archive(folder, "x86_64", size)
                write_archive(folder, "aarch64")
                installer = folder / "install_tumult.py"
                shutil.copy(ROOT / "chaos-lab/scripts/install_tumult.py", installer)
                done = subprocess.run(
                    [sys.executable, "-B", str(ROOT / "scripts/pin-lab.py")]
                    + ["9.9.9", str(folder), str(installer)],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(done.returncode == 0, passes, done.stderr)
                if not passes:
                    self.assertIn("over the 500000000", done.stderr)

    def test_a_release_has_the_chaos_lab_as_a_zip_and_a_tar_gz(self):
        self.assertEqual(self.files, [f"{BUNDLE}.tar.gz", f"{BUNDLE}.zip"])
        files = {name for name, member in self.tar.items() if member.isfile()}
        self.assertEqual(files, {n for n in self.zip if not n.endswith("/")})

    def test_the_bundle_holds_the_lab_and_the_kit_and_nothing_else(self):
        tops = {name.split("/")[1] for name in self.tar if name.count("/") > 1}
        self.assertEqual(tops, {"chaos-lab", "labs"})
        under_labs = {
            name.split("/")[2]
            for name in self.tar
            if name.startswith(f"{BUNDLE}/labs/") and name.count("/") > 2
        }
        self.assertEqual(under_labs, {"kit"})
        outside = [
            n for n in self.tar if n != BUNDLE and not n.startswith(f"{BUNDLE}/")
        ]
        self.assertEqual(outside, [])

    def test_the_start_scripts_of_the_bundle_can_run(self):
        start = f"{BUNDLE}/chaos-lab/start.sh"
        self.assertTrue(self.tar[start].mode & 0o111)
        self.assertTrue((self.zip[start].external_attr >> 16) & 0o111)
        self.assertIn(f"{BUNDLE}/chaos-lab/start.cmd", self.zip)

    def test_every_file_the_lab_builds_from_is_in_the_bundle(self):
        lab = self.unpacked / BUNDLE / "chaos-lab"
        compose = (lab / "docker-compose.yml").read_text()
        kit = re.search(r"^        kit: (\S+)$", compose, re.M)[1]
        self.assertIn("      context: .\n      dockerfile: agent/Dockerfile\n", compose)
        self.assertIn("    build: ./targets/api\n", compose)
        self.assertIn("      - ./scripts/setup.py:/setup.py:ro\n", compose)
        self.assertTrue((lab / "scripts/setup.py").is_file())
        contexts = {"kit": lab / kit}
        for dockerfile, context in (
            ("agent/Dockerfile", lab),
            ("targets/api/Dockerfile", lab / "targets/api"),
        ):
            text = (lab / dockerfile).read_text()
            for source, path in re.findall(
                r"^COPY (--from=\w+ )?(\S+) \S+$", text, re.M
            ):
                stage = source.removeprefix("--from=").strip()
                if stage and stage not in contexts:
                    continue  # a stage of the same Dockerfile
                with self.subTest(dockerfile=dockerfile, source=path):
                    self.assertTrue((contexts.get(stage, context) / path).exists())

    def test_the_release_checksums_and_uploads_the_bundle(self):
        names = step_names("release.yml", "release")
        bundle = names.index("Bundle the chaos lab")
        self.assertLess(names.index("Collect tarballs"), bundle)
        self.assertLess(bundle, names.index("Generate checksums"))
        self.assertIn(
            "sha256sum *.tar.gz *.zip *.cdx.json > SHA256SUMS.txt",
            workflow_step("release.yml", "Generate checksums"),
        )
        release = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertIn("            release/*.zip\n", release)


# A stand-in for docker: it logs its calls with the files Compose is given,
# runs `version` as STUB_TUMULT says, and fails the call that STUB_FAILS names.
STUB_LAB = """#!/bin/sh
echo "$COMPOSE_FILE|$*" >> "$STUB_LOG"
case "$*" in
  *"$STUB_FAILS"*) exit 1 ;;
  *"tumult --version"*) echo "tumult $STUB_TUMULT" ;;
esac
"""


class ChaosLabBundleStartTests(unittest.TestCase):
    """The lab of 3.1.2 could not take its own Tumult, and nobody knew before
    the release was out. So the release starts its bundle first."""

    STEP = "Start the chaos lab of the bundle"

    def run_step(self, tumult="9.9.9", fails="no such call"):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            build_bundle(folder)
            shutil.copy(ROOT / "scripts/start-lab-bundle.py", folder / "scripts")
            (folder / "stub").mkdir()
            docker = folder / "stub/docker"
            docker.write_text(STUB_LAB)
            docker.chmod(0o755)
            env = dict(
                os.environ,
                PATH=f"{folder / 'stub'}:{os.environ['PATH']}",
                STUB_LOG=str(folder / "docker.log"),
                STUB_TUMULT=tumult,
                STUB_FAILS=fails,
                GITHUB_REF="refs/tags/v9.9.9",
            )
            done = run_bash(workflow_step("release.yml", self.STEP), folder, env)
            log = folder / "docker.log"
            calls = log.read_text().splitlines() if log.exists() else []
        return done, calls

    def test_it_starts_the_lab_as_a_user_does_with_the_programs_of_the_release(self):
        done, calls = self.run_step()
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        started = [call for call in calls if "|compose up -d --build" in call]
        self.assertEqual(len(started), 1, calls)
        self.assertTrue(started[0].startswith("docker-compose.yml:"), started)
        self.assertIn("The chaos lab of the bundle runs Tumult 9.9.9.", done.stdout)
        # Nothing of it stays, so the job goes on as before.
        self.assertIn("|compose down -v", calls[-1])

    def test_a_lab_that_does_not_start_stops_the_release_and_shows_its_log(self):
        done, calls = self.run_step(fails="compose up")
        self.assertNotEqual(done.returncode, 0)
        self.assertTrue(any("|compose logs" in call for call in calls), calls)
        self.assertIn("|compose down -v", calls[-1])

    def test_a_lab_with_another_tumult_stops_the_release(self):
        done, _ = self.run_step(tumult="3.1.1")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("runs tumult 3.1.1, not tumult 9.9.9", done.stderr)

    def test_the_release_starts_its_bundle_before_it_is_published(self):
        names = step_names("release.yml", "release")
        start = names.index(self.STEP)
        self.assertLess(names.index("Bundle the chaos lab"), start)
        self.assertLess(start, names.index("Create GitHub Release"))


class SiteTests(unittest.TestCase):
    """The site tells of the newest release, so it comes with the release and
    not with each change of the docs on main."""

    def test_the_site_is_published_by_a_release_or_on_demand_only(self):
        pages = (WORKFLOWS / "pages.yml").read_text()
        trigger = re.search(r"^on:\n(.*?)\n\S", pages, re.M | re.S)[1]
        self.assertEqual(re.findall(r"^  (\w+):", trigger, re.M), ["workflow_dispatch"])
        # The release names its tag. Without one it is the branch of the call.
        self.assertIn("          ref: ${{ inputs.ref }}\n", pages)

    def test_the_release_asks_for_the_site_of_its_tag_once_it_is_out(self):
        job = workflow_job("release.yml", "site")
        self.assertIn("    needs: release\n", job)
        self.assertIn("needs.release.result == 'success'", job)
        # A release candidate is no release for a reader.
        self.assertIn("!contains(github.ref_name, '-')", job)
        self.assertIn("      actions: write\n", job)
        calls = self.run_site_step()
        # Only main may deploy the site: the environment of Pages says so.
        self.assertEqual(
            calls, ["workflow run pages.yml --repo o/r --ref main -f ref=v9.9.9"]
        )

    def run_site_step(self):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            gh = folder / "gh"
            gh.write_text('#!/bin/sh\necho "$*" >> "$STUB_LOG"\n')
            gh.chmod(0o755)
            log = folder / "gh.log"
            env = dict(
                os.environ,
                PATH=f"{folder}:{os.environ['PATH']}",
                STUB_LOG=str(log),
                GITHUB_REPOSITORY="o/r",
                TAG="v9.9.9",
            )
            done = run_bash(
                workflow_step("release.yml", "Publish the site of this release"),
                folder,
                env,
            )
            self.assertEqual(done.returncode, 0, done.stderr)
            return log.read_text().splitlines()


class StrippedProgramTests(unittest.TestCase):
    def test_every_linux_program_of_a_release_ships_without_its_symbols(self):
        """The native build has a step for it. The linker of a cross build does
        it, as the strip of the runner reads no program of another machine."""
        steps = steps_of(workflow_job("release.yml", "build"))
        cross = [run_of(step) for step in steps if "cross build" in run_of(step)]
        self.assertEqual(len(cross), 1)
        self.assertIn(" --config profile.release.strip=true ", cross[0])
        native = [step for step in steps if "name: Strip binaries\n" in step]
        self.assertIn("strip target/", run_of(native[0]))


def dockerfile_stages(path):
    """The build stages of a Dockerfile: for each FROM, its base with the
    ARG values filled in, and its instructions, one line each, comments
    left out."""
    text = re.sub(r"\\\n\s*", " ", path.read_text())
    # The build itself gives the processor of the image.
    args = {"TARGETARCH": "amd64"}
    stages = []
    for line in text.splitlines():
        line = " ".join(line.split())
        if not line or line.startswith("#"):
            continue
        if line.startswith("FROM "):
            base = re.sub(r"\$\{(\w+)\}", lambda m: args[m[1]], line.split()[1])
            stages.append((base, []))
        elif stages:
            stages[-1][1].append(line)
        elif line.startswith("ARG ") and "=" in line:
            name, value = line.removeprefix("ARG ").split("=", 1)
            args[name] = value
    return stages


def apt_stages():
    """Each stage of a Dockerfile of the repository that runs apt-get: where
    it is, its base and its instructions."""
    listed = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "--", "*Dockerfile*"],
        capture_output=True,
        text=True,
        check=True,
        timeout=30,
    )
    found = []
    for name in listed.stdout.split():
        for index, (base, lines) in enumerate(dockerfile_stages(ROOT / name)):
            if any("apt-get" in line for line in lines):
                found.append((f"{name}, stage {index + 1}", base, lines))
    return found


# What apt of an image build reads first: Debian over HTTPS, and a download
# that fails, or stalls for 30 seconds, is tried again.
APT_HTTPS = "sed -i 's|http://|https://|g' /etc/apt/sources.list.d/debian.sources"
APT_SETTINGS = (
    'Acquire::Retries "5";',
    'Acquire::http::Timeout "30";',
    'Acquire::https::Timeout "30";',
)
# The official Rust and Python images have the CA certificates that HTTPS
# needs. debian:trixie-slim has none, and its apt wants the bundle named.
CA_BASES = ("rust:", "python:", "python@")
CA_BUNDLE = "/etc/ssl/certs/ca-certificates.crt"


# The images a release publishes. Its trivy scan stops on a known flaw of
# high or critical severity that has a fix.
RELEASED_IMAGES = ("docker/Dockerfile.tumult", "docker/Dockerfile.tumultd")


class ReleasedImageTests(unittest.TestCase):
    """A released image takes the Debian security updates of its build day."""

    def test_the_runtime_of_a_released_image_upgrades_its_debian_packages(self):
        for name in RELEASED_IMAGES:
            stages = dockerfile_stages(ROOT / name)
            _, lines = stages[-1]
            runs = " ".join(line for line in lines if line.startswith("RUN "))
            with self.subTest(image=name):
                self.assertIn("apt-get upgrade -y", runs)
                update = runs.index("apt-get update")
                upgrade = runs.index("apt-get upgrade -y")
                self.assertLess(update, upgrade)
                self.assertLess(upgrade, runs.index("rm -rf /var/lib/apt/lists/*"))


class AptTests(unittest.TestCase):
    """An image build reads Debian over HTTPS, so a network that slows or
    blocks plain HTTP on port 80 does not stop it."""

    def test_every_apt_of_an_image_build_reads_debian_over_https_and_tries_again(
        self,
    ):
        stages = apt_stages()
        self.assertGreaterEqual(len(stages), 6)
        for where, _, lines in stages:
            with self.subTest(stage=where):
                runs = " ".join(line for line in lines if line.startswith("RUN "))
                self.assertIn("apt-get update", runs)
                before = runs.split("apt-get update", 1)[0]
                self.assertIn(APT_HTTPS, before)
                for setting in APT_SETTINGS:
                    self.assertIn(setting, before)

    def test_a_base_without_ca_certificates_gets_them_before_apt_runs(self):
        for where, base, lines in apt_stages():
            if base.startswith(CA_BASES):
                continue
            with self.subTest(stage=where, base=base):
                first = next(i for i, line in enumerate(lines) if "apt-get" in line)
                copies = [
                    re.match(r"COPY --from=(\S+) ", line)[1]
                    for line in lines[:first]
                    if line.startswith("COPY --from=")
                    and line.endswith(f" {CA_BUNDLE} {CA_BUNDLE}")
                ]
                self.assertEqual(len(copies), 1, f"{base} has no CA bundle")
                self.assertTrue(copies[0].startswith(CA_BASES), copies)
                self.assertIn(f'Acquire::https::CAInfo "{CA_BUNDLE}";', " ".join(lines))


def workflow_job(workflow, job):
    """The text of the job `job` of a workflow."""
    text = (ROOT / ".github/workflows" / workflow).read_text()
    match = re.search(rf"^  {re.escape(job)}:\n(.*?)(?=^  \S|\Z)", text, re.M | re.S)
    assert match, f"no job {job} in {workflow}"
    return match[1]


# A stand-in for docker in the release job. `docker buildx imagetools
# inspect --raw IMAGE` prints the index of IMAGE: an image for amd64 and
# one for arm64, each with its attestation, or for an image of
# STUB_AMD64_ONLY the index of 3.1.0, amd64 and its attestation only.
STUB_IMAGETOOLS = r"""
import json
import os
import sys

image = sys.argv[-1]
with open(os.environ["STUB_LOG"], "a") as log:
    log.write(" ".join(sys.argv[1:]) + "\n")


def entry(arch, os_name="linux"):
    return {"digest": "sha256:" + arch.ljust(64, "0"),
            "platform": {"architecture": arch, "os": os_name}}


attestation = entry("unknown", "unknown")
attestation["annotations"] = {"vnd.docker.reference.type": "attestation-manifest"}
manifests = [entry("amd64"), attestation]
if image.split(":")[0] not in os.environ.get("STUB_AMD64_ONLY", "").split():
    manifests += [entry("arm64"), attestation]
print(json.dumps({"schemaVersion": 2, "manifests": manifests}))
"""

# The images of a release, as the release job checks them for a tag v9.9.9.
RELEASE_IMAGES = [
    f"ghcr.io/mwigge/{name}:9.9.9" for name in ("tumult", "tumultd", "tumult-mcp")
]


class ReleaseImageTests(unittest.TestCase):
    """The release publishes tumult, tumultd and tumult-mcp for linux/amd64
    and linux/arm64, and checks each platform by its name."""

    VERIFY = "Verify the platforms of the images"

    def run_verify(self, amd64_only=""):
        with tempfile.TemporaryDirectory() as folder:
            stub = Path(folder)
            docker = stub / "docker"
            docker.write_text(f"#!{sys.executable}\n{STUB_IMAGETOOLS}")
            docker.chmod(0o755)
            env = dict(
                os.environ,
                PATH=f"{stub}:{os.environ['PATH']}",
                STUB_LOG=str(stub / "docker.log"),
                STUB_AMD64_ONLY=amd64_only,
                OWNER="mwigge",
                VERSION="9.9.9",
            )
            done = run_bash(workflow_step("release.yml", self.VERIFY), ROOT, env)
            log = stub / "docker.log"
            calls = log.read_text().splitlines() if log.exists() else []
        return done, calls

    def test_each_platform_builds_on_a_runner_of_its_own_architecture(self):
        # Rust under QEMU takes hours; GitHub gives public repositories
        # runners of both architectures.
        for job in ("docker", "docker-daemon"):
            with self.subTest(job=job):
                block = workflow_job("release.yml", job)
                self.assertIn("    runs-on: ${{ matrix.runner }}\n", block)
                self.assertIn(
                    "          - arch: amd64\n            runner: ubuntu-24.04\n",
                    block,
                )
                self.assertIn(
                    "          - arch: arm64\n            runner: ubuntu-24.04-arm\n",
                    block,
                )
                self.assertIn("platforms: linux/${{ matrix.arch }}\n", block)
                self.assertIn("push-by-digest=true", block)
        release = (ROOT / ".github/workflows/release.yml").read_text()
        self.assertNotIn("setup-qemu-action", release)

    def test_one_index_of_both_platforms_gets_the_version_and_latest(self):
        block = workflow_job("release.yml", "docker-merge")
        self.assertIn("    needs: [docker, docker-daemon, install]\n", block)
        self.assertIn("        image: [tumult, tumultd]\n", block)
        self.assertIn("pattern: image-digest-${{ matrix.image }}-*\n", block)
        self.assertIn(
            'docker buildx imagetools create -t "$IMAGE:$VERSION" -t "$IMAGE:latest"',
            block,
        )

    def test_the_index_names_the_image_of_each_digest_the_builds_kept(self):
        with tempfile.TemporaryDirectory() as folder:
            digests = Path(folder) / "digests"
            digests.mkdir()
            for digest in ("a" * 64, "b" * 64):
                (digests / digest).write_text("")
            stub = Path(folder) / "bin"
            stub.mkdir()
            docker = stub / "docker"
            docker.write_text('#!/bin/sh\necho "$*" >> "$STUB_LOG"\n')
            docker.chmod(0o755)
            log = Path(folder) / "docker.log"
            env = dict(
                os.environ,
                PATH=f"{stub}:{os.environ['PATH']}",
                STUB_LOG=str(log),
                IMAGE="ghcr.io/mwigge/tumultd",
                VERSION="9.9.9",
            )
            step = workflow_step("release.yml", "Publish one index of both platforms")
            done = run_bash(step, digests, env)
            calls = log.read_text().splitlines()
        self.assertEqual(done.returncode, 0, done.stderr)
        image = "ghcr.io/mwigge/tumultd"
        self.assertEqual(
            calls,
            [
                f"buildx imagetools create -t {image}:9.9.9 -t {image}:latest "
                f"{image}@sha256:{'a' * 64} {image}@sha256:{'b' * 64}"
            ],
        )

    def test_the_mcp_image_on_the_index_of_tumult_has_both_platforms(self):
        block = workflow_job("release.yml", "docker-mcp")
        self.assertIn("    needs: docker-merge\n", block)
        self.assertIn("          platforms: linux/amd64,linux/arm64\n", block)

    def test_no_job_tags_an_image_before_trivy_scans_it(self):
        # A tag publishes an image under a name. A job that scans an image
        # pushes it by its digest, and a tag names it only after the scan.
        jobs = jobs_of((WORKFLOWS / "release.yml").read_text())
        scanned = []
        for name, job in jobs.items():
            steps = steps_of(job)
            scans = [i for i, step in enumerate(steps) if SCAN in step]
            if not scans:
                continue
            scanned.append(name)
            for step in steps[: scans[0]]:
                with self.subTest(job=name, step=step.split("\n", 1)[0]):
                    self.assertFalse(tags_an_image(step))
        self.assertEqual(scanned, ["docker", "docker-daemon", "docker-mcp"])

    def test_a_step_that_names_a_tag_counts_as_a_tag(self):
        build = "uses: docker/build-push-action@x\n        with:\n"
        self.assertTrue(tags_an_image(build + "          tags: |\n            a:1\n"))
        self.assertTrue(tags_an_image(build + "          push: true\n"))
        self.assertTrue(
            tags_an_image("run: docker buildx imagetools create -t a:1 a@b\n")
        )
        by_digest = "outputs: type=image,name=a,push-by-digest=true,push=true\n"
        self.assertFalse(tags_an_image(build + "          " + by_digest))

    def test_the_mcp_image_gets_its_tags_from_the_digest_it_scanned(self):
        names = step_names("release.yml", "docker-mcp")
        tag = "Tag the scanned image"
        self.assertLess(names.index("Scan the image"), names.index(tag))
        with tempfile.TemporaryDirectory() as folder:
            stub = Path(folder)
            docker = stub / "docker"
            docker.write_text('#!/bin/sh\necho "$*" >> "$STUB_LOG"\n')
            docker.chmod(0o755)
            log = stub / "docker.log"
            env = dict(
                os.environ,
                PATH=f"{stub}:{os.environ['PATH']}",
                STUB_LOG=str(log),
                IMAGE="ghcr.io/mwigge/tumult-mcp",
                DIGEST="sha256:" + "c" * 64,
                VERSION="9.9.9",
            )
            done = run_bash(workflow_step("release.yml", tag), ROOT, env)
            calls = log.read_text().splitlines()
        self.assertEqual(done.returncode, 0, done.stderr)
        image = "ghcr.io/mwigge/tumult-mcp"
        self.assertEqual(
            calls,
            [
                f"buildx imagetools create -t {image}:9.9.9 -t {image}:latest "
                f"{image}@sha256:{'c' * 64}"
            ],
        )

    def test_the_release_is_made_only_after_the_platforms_are_checked(self):
        block = workflow_job("release.yml", "release")
        self.assertIn("    needs: [build, docker-merge, docker-mcp]\n", block)
        names = step_names("release.yml", "release")
        self.assertLess(names.index(self.VERIFY), names.index("Create GitHub Release"))

    def test_the_check_passes_when_each_image_has_both_platforms(self):
        done, calls = self.run_verify()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(
            calls,
            [f"buildx imagetools inspect --raw {image}" for image in RELEASE_IMAGES],
        )

    def test_the_check_fails_on_an_image_of_amd64_and_its_attestation_only(self):
        # Two entries, one platform: a count of the entries passed 3.1.0.
        done, _ = self.run_verify(amd64_only="ghcr.io/mwigge/tumultd")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn(
            "ghcr.io/mwigge/tumultd:9.9.9 has no image for linux/arm64. "
            "It has: linux/amd64.",
            done.stderr,
        )


WORKFLOWS = ROOT / ".github/workflows"
DEPENDABOT = ROOT / ".github/dependabot.yml"
# Folders a search for requirement and image files leaves out.
NOT_SOURCE = {"node_modules", "target", "build", "__pycache__"}


def workflow_files():
    return sorted(WORKFLOWS.glob("*.yml"))


def top_permissions(text):
    """The permissions a workflow gives every job, by scope: {} for
    `permissions: {}`, None when it sets none."""
    match = re.search(r"^permissions:(.*)\n((?:  \S.*\n)*)", text, re.M)
    if match is None:
        return None
    if match[1].strip() == "{}":
        return {}
    return dict(re.findall(r"^  ([\w-]+): (\w+)", match[2], re.M))


def jobs_of(text):
    """Each job of a workflow, by its id, with its text."""
    body = re.search(r"^jobs:\n(.*)", text, re.M | re.S)[1]
    found = re.findall(r"^  ([\w-]+):\n(.*?)(?=^  [\w-]+:\n|\Z)", body, re.M | re.S)
    return dict(found)


def steps_of(job):
    """The steps of a job, each as its text."""
    return re.split(r"^      - ", job, flags=re.M)[1:]


def run_of(step):
    """What a step runs: the text from its `run:` key on, or ""."""
    match = re.search(r"^\s*(?:- )?run:(.*)", step, re.M | re.S)
    return match[1] if match else ""


# The step of a job that scans an image for known flaws.
SCAN = '/trivy" image --scanners vuln'


def tags_an_image(step):
    """Whether a step of a workflow gives an image a tag: a build that
    pushes by a tag, or an index made under a tag."""
    if "imagetools create" in step:
        return True
    return bool(re.search(r"^\s+(tags:|push: true)", step, re.M))


def npm_audited_folders():
    """The folders whose packages a step of a workflow audits with npm at
    the moderate level: the working directory of the step, or of its job."""
    found = set()
    for workflow in workflow_files():
        for job in jobs_of(workflow.read_text()).values():
            head = re.split(r"^    steps:\n", job, maxsplit=1, flags=re.M)[0]
            default = re.search(r"^        working-directory: (\S+)$", head, re.M)
            for step in steps_of(job):
                if "npm audit --audit-level=moderate" not in run_of(step):
                    continue
                own = re.search(r"^        working-directory: (\S+)$", step, re.M)
                folder = own or default
                found.add(folder[1] if folder else ".")
    return found


def files_named(pattern):
    """The files under the root whose name matches `pattern`, relative,
    outside hidden, built and installed folders."""
    found = []
    for folder, dirs, files in os.walk(ROOT):
        dirs[:] = [d for d in dirs if not d.startswith(".") and d not in NOT_SOURCE]
        base = Path(folder).relative_to(ROOT)
        found += [str(base / f) for f in files if re.fullmatch(pattern, f)]
    return sorted(found)


def dependabot_entries():
    """Each update of .github/dependabot.yml, as its text."""
    text = DEPENDABOT.read_text()
    return re.split(r"^  - package-ecosystem: ", text, flags=re.M)[1:]


def dependabot_folders(ecosystem):
    """The folders Dependabot watches for `ecosystem`."""
    folders = []
    for entry in dependabot_entries():
        if entry.split("\n", 1)[0] != ecosystem:
            continue
        folders += re.findall(r"^    directory: (\S+)$", entry, re.M)
        folders += re.findall(r"^      - (/\S*)$", entry, re.M)
    return folders


# The targets of a release: Linux only, since 3.1.4.
RELEASE_TARGETS = [
    "x86_64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
]


class LinuxOnlyTests(unittest.TestCase):
    """3.1.3 was the last release for macOS. No workflow builds or tests
    there, and each place a Mac user reads says what to do now."""

    def test_no_job_runs_on_a_mac_and_no_archive_is_made_for_one(self):
        for workflow in workflow_files():
            with self.subTest(workflow=workflow.name):
                text = workflow.read_text().lower()
                self.assertNotIn("macos-", text)
                self.assertNotIn("apple-darwin", text)
                self.assertNotIn("release_linux_only", text)

    def test_a_release_has_the_archives_of_the_linux_targets(self):
        build = workflow_job("release.yml", "build")
        self.assertEqual(re.findall(r"- target: (\S+)", build), RELEASE_TARGETS)
        # The gnu build needs the glibc of its runner: 2.39 on ubuntu-24.04.
        # Debian 13 and Rocky Linux 10 have no newer one than 2.41 and 2.39.
        self.assertIn(
            "- target: x86_64-unknown-linux-gnu\n            os: ubuntu-24.04\n", build
        )

    def test_the_images_and_the_release_wait_for_every_build(self):
        for job in ("docker", "docker-daemon"):
            with self.subTest(job=job):
                self.assertIn("    needs: build\n", workflow_job("release.yml", job))
        # With no condition GitHub skips a job whose need failed.
        for job in (
            "docker",
            "docker-daemon",
            "install",
            "docker-merge",
            "docker-mcp",
            "release",
        ):
            with self.subTest(job=job):
                self.assertNotRegex(workflow_job("release.yml", job), r"(?m)^    if: ")

    def test_the_programs_start_on_five_distributions_before_a_tag_is_set(self):
        # docker-merge gives the images their tags, and the release waits for
        # it. A program that does not start stops both.
        job = workflow_job("release.yml", "install")
        self.assertIn("    needs: build\n", job)
        self.assertIn("runner: [ubuntu-24.04, ubuntu-24.04-arm]", job)
        self.assertIn("python3 scripts/check-install.py", job)
        self.assertNotIn("continue-on-error", job)
        self.assertIn("install]\n", workflow_job("release.yml", "docker-merge"))

    def test_an_archive_that_is_missing_stops_its_build(self):
        steps = steps_of(workflow_job("release.yml", "build"))
        uploads = [step for step in steps if "actions/upload-artifact@" in step]
        self.assertEqual(len(uploads), 2)
        for step in uploads:
            self.assertIn("if-no-files-found: error", step)

    def test_the_pages_for_a_new_user_say_what_a_mac_user_does_now(self):
        for page in (
            "README.md",
            "docs/get-started/index.md",
            "docs/security/upgrade-to-3-1-4.md",
        ):
            text = " ".join((ROOT / page).read_text().split())
            with self.subTest(page=page):
                self.assertIn("3.1.3 is the last release for macOS", text)
                self.assertIn("container images", text)
                self.assertIn("Linux machine", text)


class WslTests(unittest.TestCase):
    """The job that runs Tumult in WSL 2 on Windows, and the script it
    starts there."""

    WSL_2 = "6.18.68.2-microsoft-standard-WSL2"

    def smoke(self, mode, release, journal=""):
        """Run wsl-smoke.sh in a folder with stand-ins of the programs, whose
        run writes `journal`; give what it did and the calls of the
        stand-ins."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "scripts").mkdir()
            shutil.copy(ROOT / "scripts/wsl-smoke.sh", root / "scripts")
            (root / "bin").mkdir()
            log = root / "calls"
            log.write_text("")
            for path in ("tumult", "tumultd", "bin/python3"):
                program = root / path
                program.write_text(f'#!/bin/sh\necho "{path} $1" >> "{log}"\n')
                program.chmod(0o755)
            (root / "journal").write_text(journal)
            with (root / "tumult").open("a") as tumult:
                tumult.write(f'cat "{root}/journal" > journal.toon\n')
            uname = root / "bin/uname"
            uname.write_text(f"#!/bin/sh\necho {release}\n")
            uname.chmod(0o755)
            done = subprocess.run(
                ["sh", str(root / "scripts/wsl-smoke.sh"), mode],
                env={"PATH": f"{root}/bin:/usr/bin:/bin", "TMPDIR": folder},
                capture_output=True,
                text=True,
                timeout=10,
            )
            return done, log.read_text().replace(folder, "").splitlines()

    def test_the_job_runs_in_wsl_2_with_systemd_on_and_off(self):
        job = workflow_job("wsl.yml", "wsl")
        self.assertIn("    runs-on: windows-2025\n", job)
        self.assertIn('        systemd: ["true", "false"]\n', job)
        self.assertIn("          wsl-version: 2\n", job)
        for mode in ("runs", "serve", "network"):
            with self.subTest(mode=mode):
                self.assertRegex(job, rf"wsl-smoke\.sh'?,? '?{mode}")

    def test_the_job_runs_the_programs_as_a_release_builds_them(self):
        def build(workflow):
            steps = steps_of(workflow_job(workflow, "build"))
            [step] = [step for step in steps if "cross build" in run_of(step)]
            return run_of(step).strip().splitlines()[0]

        target = "x86_64-unknown-linux-musl"
        released = build("release.yml").replace("${{ matrix.target }}", target)
        self.assertEqual(build("wsl.yml"), released)

    def test_the_script_stops_outside_wsl_2(self):
        for release in ("6.12.0-generic", "4.4.0-26100-Microsoft"):
            with self.subTest(release=release):
                done, calls = self.smoke("runs", release)
                self.assertEqual(done.returncode, 1)
                self.assertIn(f"not WSL 2: its kernel is {release}", done.stderr)
                self.assertEqual(calls, [])

    def test_the_script_runs_an_experiment_and_starts_the_daemon(self):
        done, calls = self.smoke("runs", self.WSL_2)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(
            calls,
            [
                "tumult --version",
                "tumult init",
                "tumult run",
                "bin/python3 /scripts/smoke-daemon-binary.py",
            ],
        )

    def test_the_script_fails_when_the_delay_is_not_in_the_measured_ping(self):
        row = '  verify-under-latency,probe,succeeded,17985472,219,"{}","",""\n'
        for journal, passes in (
            (row.format("200.014"), True),
            (row.format("0.031"), False),
            ("", False),
        ):
            with self.subTest(journal=journal):
                done, _ = self.smoke("network", self.WSL_2, journal)
                self.assertEqual(done.returncode == 0, passes, done.stdout)


class WorkflowSecurityTests(unittest.TestCase):
    """Each workflow reads only by default, runs only pinned tools, and the
    security checks of docs/security-assessment.md run on each pull
    request."""

    SECURITY = WORKFLOWS / "security.yml"

    def test_every_action_names_the_tag_of_its_commit_in_a_comment(self):
        # A commit can not move; the comment says which release it is.
        found = 0
        for workflow in workflow_files():
            text = workflow.read_text()
            for line in re.findall(r"^\s*(?:- )?uses: .*$", text, re.M):
                found += 1
                with self.subTest(workflow=workflow.name, line=line.strip()):
                    # A version, not a branch such as stable or master:
                    # a branch moves away from the commit it names.
                    self.assertRegex(
                        line,
                        r"uses: [\w.-]+/[\w./-]+@[0-9a-f]{40}\s+# v?\d[\w.-]*(\s|$)",
                    )
        self.assertGreater(found, 20)

    def test_every_workflow_gives_its_jobs_read_access_only(self):
        # A job that writes says so itself, so no other job of the
        # workflow gets that right.
        for workflow in workflow_files():
            with self.subTest(workflow=workflow.name):
                granted = top_permissions(workflow.read_text())
                self.assertIsNotNone(granted, "no permissions at the top")
                writes = {k: v for k, v in granted.items() if v not in ("read", "none")}
                self.assertEqual(writes, {})

    def test_npm_audits_the_packages_of_every_lock_file(self):
        # The web UI, the pages of the labs, the diagram tools and the MCP
        # conformance suite, each at the level of the web UI.
        locks = {str(Path(lock).parent) for lock in files_named(r"package-lock\.json")}
        self.assertEqual(
            locks,
            {"web", "chaos-lab", "scripts/diagrams", "scripts/mcp-conformance"},
        )
        self.assertLessEqual(locks, npm_audited_folders())

    def test_a_push_to_main_does_not_cancel_the_weekly_scan(self):
        # The weekly scan and a push to main run on the same ref. The name
        # of the event keeps each in a group of its own.
        text = self.SECURITY.read_text()
        group = re.search(r"^concurrency:\n  group: (.+)\n", text, re.M)[1]
        self.assertIn("${{ github.event_name }}", group)
        self.assertIn("${{ github.ref }}", group)

    def test_only_the_code_scan_writes_security_events(self):
        scanners = []
        for workflow in workflow_files():
            for name, job in jobs_of(workflow.read_text()).items():
                if "security-events: write" in job:
                    scanners.append((workflow.name, name))
                    self.assertIn("github/codeql-action/analyze@", job)
        self.assertEqual(scanners, [("security.yml", "code")])

    def test_every_tool_a_workflow_downloads_is_checked_against_its_sha256(self):
        tools = set()
        for workflow in workflow_files():
            for job in jobs_of(workflow.read_text()).values():
                for step in steps_of(job):
                    run = run_of(step)
                    for tool in re.findall(
                        r"github\.com/[\w.-]+/([\w.-]+)/releases", run
                    ):
                        tools.add(tool)
                        with self.subTest(workflow=workflow.name, tool=tool):
                            self.assertRegex(run, r"sha256sum (-c|--check)")
        self.assertLessEqual({"protobuf", "oha", "gitleaks", "zizmor", "trivy"}, tools)

    def test_each_pull_request_and_main_get_the_security_jobs(self):
        text = self.SECURITY.read_text()
        trigger = re.search(r"^on:\n(.*?)\n(?=\S)", text, re.M | re.S)[1]
        for event in ("push:", "pull_request:", "schedule:", "workflow_dispatch:"):
            with self.subTest(event=event):
                self.assertIn(f"  {event}", trigger)
        self.assertLessEqual(
            {"secrets", "code", "python-deps", "workflows"}, set(jobs_of(text))
        )

    def test_the_secret_scan_can_read_the_whole_history(self):
        job = jobs_of(self.SECURITY.read_text())["secrets"]
        self.assertIn("fetch-depth: 0", job)
        self.assertRegex(job, r'gitleaks" git --redact')

    def test_the_code_scan_reads_rust_typescript_and_python(self):
        job = jobs_of(self.SECURITY.read_text())["code"]
        self.assertIn("language: [rust, javascript-typescript, python]", job)
        self.assertIn("github/codeql-action/init@", job)

    def test_pip_audit_reads_every_requirements_file_of_the_labs_and_services(self):
        job = jobs_of(self.SECURITY.read_text())["python-deps"]
        files = files_named(r"requirements.*\.txt|requirements\.lock")
        self.assertIn("forecastd/requirements.lock", files)
        for name in files:
            with self.subTest(file=name):
                self.assertRegex(job, rf"(?m)^\s+{re.escape(name)}(?: \\|; do)$")

    def test_every_ignored_python_advisory_says_why(self):
        job = jobs_of(self.SECURITY.read_text())["python-deps"]
        lines = job.splitlines()
        ignored = [i for i, line in enumerate(lines) if "--ignore-vuln" in line]
        self.assertGreater(len(ignored), 0)
        for index in ignored:
            with self.subTest(line=lines[index].strip()):
                above = lines[index - 1].strip()
                self.assertTrue(above.startswith("#") or "--ignore-vuln" in above)

    def test_zizmor_reads_the_workflows_and_the_dependabot_settings(self):
        job = jobs_of(self.SECURITY.read_text())["workflows"]
        self.assertRegex(job, r'"\$RUNNER_TEMP/zizmor/zizmor" \.\n')

    def test_every_checkout_keeps_no_credential_unless_its_job_pushes(self):
        for workflow in workflow_files():
            for name, job in jobs_of(workflow.read_text()).items():
                if "git push" in job:
                    continue
                for step in steps_of(job):
                    if "actions/checkout@" not in step:
                        continue
                    with self.subTest(workflow=workflow.name, job=name):
                        self.assertIn("persist-credentials: false", step)

    def test_dependabot_merges_only_what_dependabot_opened(self):
        # github.actor is whoever acted last on the pull request.
        text = (WORKFLOWS / "dependabot-automerge.yml").read_text()
        self.assertNotRegex(text, r"if: .*github\.actor")
        self.assertIn(
            "if: github.event.pull_request.user.login == 'dependabot[bot]'", text
        )

    def test_dependabot_watches_npm_pip_and_docker_once_a_quarter(self):
        # The lock of forecastd is made by pip-compile with hashes, which
        # Dependabot can not write; pip-audit reads it each week.
        expected = {
            "npm": files_named(r"package-lock\.json"),
            "pip": files_named(r"requirements.*\.txt"),
            "docker": files_named(r"Dockerfile.*"),
        }
        for ecosystem, files in expected.items():
            watched = dependabot_folders(ecosystem)
            for name in files:
                folder = "/" + str(Path(name).parent).removeprefix(".")
                with self.subTest(ecosystem=ecosystem, file=name):
                    self.assertIn(folder.rstrip("/") or "/", watched)
        for entry in dependabot_entries():
            ecosystem = entry.split("\n", 1)[0]
            with self.subTest(entry=ecosystem):
                self.assertIn("    cooldown:\n      default-days: 7\n", entry)
                if ecosystem in expected:
                    self.assertIn("      interval: quarterly\n", entry)
                    self.assertIn("    groups:\n", entry)

    def test_a_release_restores_no_cache(self):
        # A cache another run wrote must not reach a release binary or image.
        text = (WORKFLOWS / "release.yml").read_text()
        for cache in ("rust-cache@", "cache: npm", "type=gha"):
            with self.subTest(cache=cache):
                self.assertNotIn(cache, text)
        # setup-node caches the package manager of package.json by itself
        # unless told not to.
        steps = re.findall(r"uses: actions/setup-node@.*\n((?:\s{8,}.*\n)*)", text)
        self.assertGreater(len(steps), 0)
        for step in steps:
            with self.subTest(step=step):
                self.assertIn("package-manager-cache: false", step)

    def test_the_code_scan_leaves_out_test_code(self):
        # Tests hold made-up passwords and keys on purpose. A path that names
        # no file is out of date, and what it named is scanned again.
        config = (ROOT / ".github/codeql/codeql-config.yml").read_text()
        ignored = config.split("\npaths-ignore:\n")[1]
        paths = [
            line.strip()[2:].strip("'")
            for line in ignored.splitlines()
            if line.strip().startswith("- ")
        ]
        files = subprocess.run(
            ["git", "-C", str(ROOT), "ls-files"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.splitlines()
        left_out = set()
        for path in paths:
            # `**/` is any folders or none, `**` anything, `*` part of a name.
            parts = re.split(r"(\*\*/|\*\*|\*)", path)
            signs = {"**/": "(?:.*/)?", "**": ".*", "*": "[^/]*"}
            rule = "".join(signs.get(part, re.escape(part)) for part in parts)
            named = {name for name in files if re.fullmatch(rule, name)}
            left_out |= named
            with self.subTest(path=path):
                self.assertTrue(named, "names no file")
        for test in (
            "scripts/test-distribution.py",
            "tumult-api/tests/api/drafts.rs",
            "tumult-http/src/tests.rs",
            "tumult-ingest/src/otap/hostile_ipc.rs",
            "web/live-tests/daemon.ts",
            "web/src/lib/components/dr-test-data.ts",
            "web/src/lib/dr.test.ts",
            "web/tests/charts.ts",
        ):
            with self.subTest(test=test):
                self.assertIn(test, left_out)
        # The tools and the proofs run for real, and `dr_test.rs` builds the
        # evidence of a DR test.
        for source in (
            "scripts/check-images.py",
            "scripts/proof/images/check.py",
            "tumult-compliance/src/builders/dr_test.rs",
            "web/src/lib/dr.ts",
        ):
            with self.subTest(source=source):
                self.assertIn(source, files)
                self.assertNotIn(source, left_out)

    def test_each_image_is_scanned_before_the_release_tags_it(self):
        for job in ("docker", "docker-daemon"):
            with self.subTest(job=job):
                names = step_names("release.yml", job)
                scan = names.index("Scan the image")
                self.assertLess(names.index("Build and push by digest"), scan)
                self.assertLess(scan, names.index("Keep the digest"))
        names = step_names("release.yml", "docker-mcp")
        self.assertLess(
            names.index("Build and push by digest"), names.index("Scan the image")
        )
        self.assertIn("docker-mcp", workflow_job("release.yml", "release"))
        scan = workflow_step("release.yml", "Scan the image")
        self.assertIn("--severity HIGH,CRITICAL --ignore-unfixed --exit-code 1", scan)

    def test_the_release_ships_an_sbom_of_the_source_and_of_each_image(self):
        release = (WORKFLOWS / "release.yml").read_text()
        self.assertIn('trivy" fs --format cyclonedx', release)
        self.assertEqual(release.count('trivy" image --format cyclonedx'), 3)
        self.assertIn("            release/*.cdx.json\n", release)
        self.assertIn(
            "sha256sum *.tar.gz *.zip *.cdx.json > SHA256SUMS.txt",
            workflow_step("release.yml", "Generate checksums"),
        )


if __name__ == "__main__":
    unittest.main()
