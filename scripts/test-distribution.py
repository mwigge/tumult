#!/usr/bin/env python3
"""Regression checks for deployment contracts and installer failure handling."""

import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from threading import Thread

ROOT = Path(__file__).resolve().parents[1]
DEMO = ROOT / "docker/docker-compose.demo.yml"
KRONIKA = ROOT / "docker/docker-compose.kronika.yml"
COLLECTOR = ROOT / "docker/tumult-collector"
# The demo and Krönika are one compose project, started from the repository
# root with the values of .env.
ONE_STACK = (
    "docker compose --env-file .env -p tumult-demo"
    " -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml"
)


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

    def test_service_workspaces_are_persisted_and_writable(self):
        manifest = (ROOT / "deploy/k8s/tumult-mcp.yaml").read_text()
        workdir = re.search(r"^\s+workingDir: (.+)$", manifest, re.M)
        self.assertIsNotNone(workdir, "MCP writes journals in its working directory")
        mounts = re.findall(r"mountPath: ([^ }]+)", manifest)
        self.assertIn(workdir[1], mounts)
        self.assertIn("/tmp", mounts)
        unit = (ROOT / "deploy/systemd/tumult-mcp.service").read_text()
        state = re.search(r"^StateDirectory=(.+)$", unit, re.M)[1]
        self.assertIn(f"WorkingDirectory=/var/lib/{state}", unit)

    def test_daemon_packages_script_plugins_and_network_helper(self):
        image = (ROOT / "docker/Dockerfile.tumultd").read_text()
        self.assertRegex(image, r"cargo build[^\n]+-p tumult-net")
        self.assertRegex(
            image, r"COPY --from=builder .*/tumult-net-proxyd /usr/local/bin/"
        )
        self.assertRegex(image, r"COPY plugins/ /opt/tumult/plugins/")
        self.assertIn("TUMULT_PLUGIN_PATH=/opt/tumult/plugins", image)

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

    def test_the_check_collector_only_sends_to_the_daemon_of_the_check(self):
        # demo-check makes the collector of the demo again with this file.
        # The pipelines to the daemon are in config.yaml now: the file only
        # names another daemon and its token.
        overlay = (ROOT / "docker/docker-compose.demo-check.yml").read_text()
        collector = service(overlay, "tumult-collector")
        self.assertEqual(re.findall(r"^    (\S+):", collector, re.M), ["environment"])
        self.assertIn(
            "      TUMULTD_OTLP_ENDPOINT: http://${KRONIKA_NAME_PREFIX:?set by "
            "scripts/demo-check.sh}-tumultd:4318\n",
            collector,
        )
        self.assertIn(
            "      TUMULTD_INGEST_TOKEN: ${KRONIKA_INGEST_TOKEN:?set by "
            "scripts/demo-check.sh}\n",
            collector,
        )
        self.assertFalse((ROOT / "docker/tumult-collector/check.yaml").exists())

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

    def test_daemon_templates_disable_automatic_retention(self):
        manifest = (ROOT / "deploy/k8s/tumultd.yaml").read_text()
        unit = (ROOT / "deploy/systemd/tumultd.service").read_text()
        self.assertRegex(manifest, r'name: TUMULTD_RUN_RETENTION_DAYS, value: "0"')
        self.assertIn("Environment=TUMULTD_RUN_RETENTION_DAYS=0\n", unit)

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
        ui = re.search(r'^\s+- "(\d+):8080"\s+# SigNoz UI$', compose, re.M)[1]
        script = (ROOT / "docker/signoz/dashboards/import-dashboards.sh").read_text()
        default = re.search(r'^SIGNOZ_URL="\$\{1:-([^}]+)\}"$', script, re.M)[1]
        self.assertEqual(default, f"http://localhost:{ui}")

    def run_installer(
        self, failure, on_path=(), path_first=(), env=None, from_parent=False
    ):
        """Run install.sh in a mock checkout with a home of its own. `on_path`
        names folders under that home to create and put on the PATH, after the
        folders of `path_first`. The result also carries the home, kept until the test ends.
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
        mock_bin.mkdir()
        for command in ("git", "cargo", "docker", "make", "cp", "sleep"):
            mock = mock_bin / command
            # cp logs the call and then copies, so the installer can check
            # what it installed.
            real = 'exec /bin/cp "$@"' if command == "cp" else "exit 0"
            if command == "docker":
                # MOCK_DOCKER_FAILS names a compose file whose calls fail.
                real = (
                    'case "$*" in *"${MOCK_DOCKER_FAILS:-no such call}"*) exit 23 ;; esac\n'
                    "exit 0"
                )
            mock.write_text(
                "#!/bin/sh\n"
                f'echo "{command} $*" >> "$MOCK_LOG"\n'
                f'[ "$MOCK_FAILURE" != "{command}" ] || exit 23\n'
                f"{real}\n"
            )
            mock.chmod(0o755)
        (root / "scripts").mkdir()
        shutil.copy(ROOT / "scripts/ui-up.sh", root / "scripts/ui-up.sh")
        shutil.copy(ROOT / ".env.example", root / ".env.example")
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
        result = subprocess.run(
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
                **(env or {}),
            },
            capture_output=True,
            text=True,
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

    def test_installer_puts_tumult_in_a_user_folder_that_is_on_the_path(self):
        # No write access to /usr/local/bin is the normal case on a managed
        # Mac: the command must still work when the installer ends.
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

    UI_UP = f"{ONE_STACK} up -d --pull never tumultd seed report"

    def test_installer_starts_the_web_ui_and_ends_with_its_address(self):
        result, calls = self.run_installer("", on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(self.UI_UP, calls)
        hints = result.stdout.split("Tumult is ready!", 1)[1]
        self.assertIn("http://localhost:14318/", hints)
        self.assertRegex(hints, r"Password:  [0-9a-f]{32}\n")
        self.assertIn("Runs > New run", hints)

    def test_installer_leaves_the_web_ui_credentials_for_their_owner_only(self):
        result, _ = self.run_installer("", on_path=[".cargo/bin"])
        self.assertEqual(result.returncode, 0, result.stderr)
        env = result.root / ".env"
        self.assertRegex(env.read_text(), r"KRONIKA_BOOTSTRAP_ADMIN_PASSWORD=\w{12}")
        self.assertEqual(oct(env.stat().st_mode & 0o777), "0o600")

    def test_installer_skips_the_web_ui_when_asked(self):
        result, calls = self.run_installer(
            "", on_path=[".cargo/bin"], env={"TUMULT_SKIP_UI": "1"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("kronika", calls)
        hints = result.stdout.split("Tumult is ready!", 1)[1]
        self.assertIn("make ui", hints)
        self.assertNotIn("Password:", hints)

    def test_a_web_ui_that_does_not_start_keeps_the_install(self):
        result, _ = self.run_installer(
            "", on_path=[".cargo/bin"], env={"MOCK_DOCKER_FAILS": "kronika.yml"}
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("The web UI did not start", result.stdout)
        hints = result.stdout.split("Tumult is ready!", 1)[1]
        self.assertIn("make ui", hints)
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
        hints = result.stdout.split("Quick start:", 1)[1]
        self.assertIn("  cd ", hints)
        self.assertNotIn("postgres-failover", hints)
        self.assertIn("https://tumult.rs", hints)
        self.assertNotIn("github.io", hints)


def run_ui_up(env_text=None, port_holder="", args=(), env_mode=None, stale_tmp=False):
    """Run scripts/ui-up.sh in a copy of the repository with a docker that
    only logs its calls. Returns the result, the .env text and the calls.

    `env_mode` is the mode of the .env that `env_text` writes. `stale_tmp`
    leaves an .env.tmp that everyone can read, as a run that stopped
    halfway does. The result also carries the mode of .env at the end
    (`env_mode`) and the mode of each file that mv moved (`moved`)."""
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        repo = root / "repo"
        (repo / "scripts").mkdir(parents=True)
        shutil.copy(ROOT / "scripts/ui-up.sh", repo / "scripts/ui-up.sh")
        shutil.copy(ROOT / ".env.example", repo / ".env.example")
        if env_text is not None:
            (repo / ".env").write_text(env_text)
        if env_mode is not None:
            (repo / ".env").chmod(env_mode)
        if stale_tmp:
            (repo / ".env.tmp").write_text("KRONIKA_INGEST_TOKEN=\n")
            (repo / ".env.tmp").chmod(0o644)
        stub = root / "bin"
        stub.mkdir()
        docker = stub / "docker"
        # `docker ps` names the container that holds the port, if any.
        docker.write_text(
            '#!/bin/sh\necho "docker $*" >> "$STUB_LOG"\n'
            'case "$1" in ps) [ -z "$STUB_PS" ] || echo "$STUB_PS" ;; esac\n'
        )
        docker.chmod(0o755)
        # mv logs the mode of the file it moves, and then moves it.
        mv = stub / "mv"
        mv.write_text(
            '#!/bin/sh\nls -l "$1" | cut -c1-10 >> "$STUB_MOVES"\nexec /bin/mv "$@"\n'
        )
        mv.chmod(0o755)
        log = root / "calls.log"
        log.write_text("")
        moves = root / "moves.log"
        moves.write_text("")
        # The usual umask: a file that the script makes without care is
        # readable by everyone.
        result = subprocess.run(
            ["sh", str(repo / "scripts/ui-up.sh"), *args],
            cwd=root,
            env={
                **os.environ,
                "PATH": f"{stub}:{os.environ['PATH']}",
                "STUB_LOG": str(log),
                "STUB_MOVES": str(moves),
                "STUB_PS": port_holder,
            },
            capture_output=True,
            text=True,
            timeout=10,
            umask=0o022,
        )
        result.env_mode = (repo / ".env").stat().st_mode & 0o777
        result.moved = moves.read_text().split()
        return result, (repo / ".env").read_text(), log.read_text()


def env_value(text, key):
    return re.findall(rf"^{key}=(.*)$", text, re.M)[-1]


class WebUiLauncherTests(unittest.TestCase):
    def test_it_writes_values_that_keep_the_rules_of_the_daemon(self):
        result, env, calls = run_ui_up()
        self.assertEqual(result.returncode, 0, result.stderr)
        password = env_value(env, "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
        self.assertGreaterEqual(len(password), 12)
        self.assertRegex(env_value(env, "KRONIKA_BOOTSTRAP_TOKEN"), r"^kro_.{20,}$")
        self.assertTrue(env_value(env, "KRONIKA_INGEST_TOKEN"))
        # One line per key: the empty lines of .env.example are filled.
        self.assertEqual(len(re.findall(r"^KRONIKA_INGEST_TOKEN=", env, re.M)), 1)
        # The image is built before the start, and the start pulls nothing:
        # the seed service runs the image that the tumultd service builds.
        # Krönika starts as its part of the one project of the demo.
        build = calls.index(f"{ONE_STACK} build tumultd\n")
        up = calls.index(f"{ONE_STACK} up -d --pull never tumultd seed report\n")
        self.assertLess(build, up)
        self.assertIn("http://localhost:14318/", result.stdout)
        self.assertIn(f"Password:  {password}", result.stdout)
        self.assertIn("Runs > New run", result.stdout)

    def test_it_moves_to_other_ports_when_a_collector_holds_14318(self):
        # The collector answers "404 page not found" where the UI should be.
        result, env, _ = run_ui_up(port_holder="tumult-collector")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(env_value(env, "KRONIKA_HOST_HTTP_PORT"), "24318")
        self.assertEqual(env_value(env, "KRONIKA_HOST_GRPC_PORT"), "24317")
        self.assertIn("http://localhost:24318/", result.stdout)
        self.assertNotIn("http://localhost:14318/", result.stdout)

    def test_it_keeps_14318_when_the_ui_itself_holds_it(self):
        result, env, _ = run_ui_up(port_holder="tumult-kronika-tumultd")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("KRONIKA_HOST_HTTP_PORT=", env)
        self.assertIn("http://localhost:14318/", result.stdout)

    def test_reset_deletes_the_demo_data_and_keeps_the_password_of_env(self):
        mine = "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD=my-own-password\n"
        result, env, calls = run_ui_up(mine, args=["--reset"])
        self.assertEqual(result.returncode, 0, result.stderr)
        down = calls.index(f"{ONE_STACK} down\n")
        # The volume of Krönika in the one project.
        self.assertIn("docker volume rm -f tumult-demo_tumult-kronika-data\n", calls)
        gone = calls.index("docker volume rm -f tumult-demo_tumult-kronika-data\n")
        self.assertLess(down, gone)
        up = calls.index(f"{ONE_STACK} up -d --pull never tumultd seed report\n")
        self.assertLess(gone, up)
        self.assertIn("Password:  my-own-password", result.stdout)

    def test_env_only_writes_the_values_and_starts_nothing(self):
        # make demo writes .env this way before it starts the whole stack.
        result, env, calls = run_ui_up(args=["--env-only"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(env_value(env, "KRONIKA_BOOTSTRAP_TOKEN"), r"^kro_.{20,}$")
        self.assertTrue(env_value(env, "KRONIKA_INGEST_TOKEN"))
        self.assertEqual(oct(result.env_mode), "0o600")
        self.assertNotIn("docker compose", calls)
        self.assertNotIn("Password:", result.stdout)

    def test_a_plain_start_deletes_nothing_and_names_the_reset(self):
        result, _, calls = run_ui_up()
        self.assertNotIn("volume rm", calls)
        self.assertNotIn(" down", calls)
        self.assertIn("make ui-reset", result.stdout)

    def test_it_keeps_the_values_of_an_existing_env_file(self):
        mine = "OTHER=1\nKRONIKA_BOOTSTRAP_ADMIN_PASSWORD=my-own-password\n"
        result, env, _ = run_ui_up(mine)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(env.startswith(mine))
        self.assertIn("Password:  my-own-password", result.stdout)
        self.assertRegex(env_value(env, "KRONIKA_BOOTSTRAP_TOKEN"), r"^kro_.{20,}$")

    def test_a_new_env_file_is_for_its_owner_only(self):
        # It holds the password of admin and the tokens. Each rewrite moves
        # a file that only the owner can read, so they are never open.
        result, _, _ = run_ui_up()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(oct(result.env_mode), "0o600")
        self.assertEqual(result.moved, ["-rw-------"] * 3)

    def test_a_rewritten_env_file_is_for_its_owner_only(self):
        # A copy of .env.example made by hand has the usual mode.
        example = (ROOT / ".env.example").read_text()
        result, env, _ = run_ui_up(example, env_mode=0o644)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(env_value(env, "KRONIKA_INGEST_TOKEN"), r"^kro_.{20,}$")
        self.assertEqual(oct(result.env_mode), "0o600")

    def test_an_env_file_for_its_owner_only_stays_so_when_rewritten(self):
        mine = (
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD=my-own-password\n"
            "KRONIKA_INGEST_TOKEN=\n"
        )
        result, env, _ = run_ui_up(mine, env_mode=0o600)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertRegex(env_value(env, "KRONIKA_INGEST_TOKEN"), r"^kro_.{20,}$")
        self.assertEqual(oct(result.env_mode), "0o600")

    def test_an_open_tmp_file_of_a_stopped_run_does_not_open_the_env_file(self):
        # One empty value, so one rewrite: it reuses the open .env.tmp.
        mine = (
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD=my-own-password\n"
            "KRONIKA_BOOTSTRAP_TOKEN=kro_my_own_token_0123456789\n"
            "KRONIKA_INGEST_TOKEN=\n"
        )
        result, env, _ = run_ui_up(mine, env_mode=0o600, stale_tmp=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.moved, ["-rw-r--r--"])
        self.assertRegex(env_value(env, "KRONIKA_INGEST_TOKEN"), r"^kro_.{20,}$")
        self.assertEqual(oct(result.env_mode), "0o600")

    def test_make_ui_runs_the_launcher(self):
        makefile = (ROOT / "Makefile").read_text()
        self.assertRegex(makefile, r"(?m)^ui:\n\t@sh scripts/ui-up\.sh$")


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
    """The text of each service of the one stack, by name."""
    found = {}
    for path in (DEMO, KRONIKA):
        text = path.read_text()
        found.update({name: service(text, name) for name in service_names(text)})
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


def make_dry_run(*args):
    """The commands `make -n` prints for `args`, in the repository."""
    env = {k: v for k, v in os.environ.items() if k not in ("SIGNOZ", "MAKEFLAGS")}
    result = subprocess.run(
        ["make", "-n", "--no-print-directory", "-C", str(ROOT), *args],
        env=env,
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )
    return result.stdout.splitlines()


class OneStackTests(unittest.TestCase):
    """The demo and Krönika are one compose project, tumult-demo."""

    def test_the_demo_and_kronika_are_one_compose_project(self):
        for path in (DEMO, KRONIKA):
            with self.subTest(file=path.name):
                self.assertRegex(path.read_text(), r"(?m)^name: tumult-demo$")
        makefile = (ROOT / "Makefile").read_text()
        self.assertRegex(makefile, rf"(?m)^COMPOSE_DEMO\s*=\s*{re.escape(ONE_STACK)}$")
        launcher = (ROOT / "scripts/ui-up.sh").read_text()
        self.assertIn(f'COMPOSE="{ONE_STACK}"\n', launcher)

    def test_the_stack_has_one_network_and_it_is_the_default_of_the_project(self):
        # Krönika names no network: its services join the default one.
        self.assertEqual(top_level(DEMO.read_text(), "networks"), DEFAULT_NETWORK)
        self.assertIsNone(top_level(KRONIKA.read_text(), "networks"))
        for name, block in stack_services().items():
            with self.subTest(service=name):
                self.assertNotRegex(block, r"(?m)^    networks:")

    def test_every_port_of_the_stack_binds_loopback(self):
        for name, block in stack_services().items():
            ports = list_items(block, "ports")
            with self.subTest(service=name):
                for port in ports:
                    self.assertRegex(port, r'^"127\.0\.0\.1:[^"]+"$')

    def test_the_collector_publishes_no_otlp_port(self):
        # tumultd of Krönika takes 14317 and 14318. The collector keeps only
        # its self-telemetry, where demo-check counts the spans.
        services = stack_services()
        self.assertEqual(
            list_items(services["tumult-collector"], "ports"),
            ['"127.0.0.1:18888:8888"'],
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
        # Only forecastd waits for a profile; SigNoz is in the default set.
        profiled = {
            name for name, block in services.items() if "    profiles:" in block
        }
        self.assertEqual(profiled, {"forecastd"})
        self.assertEqual(
            list_items(services["signoz"], "ports"), ['"127.0.0.1:3301:8080"']
        )
        # The collector starts once SigNoz is healthy: its ClickHouse
        # exporter needs SigNoz at start.
        collector = services["tumult-collector"]
        depends = collector.split("    depends_on:\n", 1)[1]
        self.assertTrue(
            depends.startswith("      signoz:\n        condition: service_healthy\n"),
            depends,
        )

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
        signoz = ("clickhouse", "otlp/signoz")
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
                self.assertIn("otlp/signoz", listed)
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
                "traces/tumultd": ["otlphttp/tumultd"],
                "logs/entity_events": ["otlphttp/tumultd"],
            },
        )
        # A pipeline that config.yaml names too would replace that one.
        self.assertFalse(
            set(found) & set(pipelines(COLLECTOR.joinpath("config.yaml").read_text()))
        )
        exporter = exporters(daemon)["otlphttp/tumultd"]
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
            "      TUMULT_DAEMON_TOKEN: "
            "${TUMULT_MCP_DAEMON_TOKEN:-${KRONIKA_BOOTSTRAP_TOKEN:-}}\n",
            environment,
        )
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
        self.assertNotRegex(demo, r"\$\{\w+:?\?")
        names = set(service_names(demo))
        for name in names:
            block = service(demo, name)
            needs = re.findall(r"^      ([\w-]+):\n        condition:", block, re.M)
            with self.subTest(service=name):
                self.assertLessEqual(set(needs), names)

    def test_the_demo_targets_start_the_one_project(self):
        demo = make_dry_run("demo")
        self.assertIn("sh scripts/ui-up.sh --env-only", demo)
        self.assertLess(
            demo.index("sh scripts/ui-up.sh --env-only"),
            demo.index(f"{ONE_STACK} up -d"),
        )
        self.assertIn(f"{ONE_STACK} build", demo)
        check = make_dry_run("demo-check")
        self.assertIn("sh scripts/ui-up.sh --env-only", check)
        self.assertIn(f"{ONE_STACK} up -d", check)
        self.assertIn(f"{ONE_STACK} down", make_dry_run("ui-down"))

    def test_the_demo_starts_signoz_and_imports_its_dashboards_by_default(self):
        demo = make_dry_run("demo")
        self.assertIn(f"{ONE_STACK} up -d", demo)
        self.assertNotIn("--scale", " ".join(demo))
        self.assertIn("import-dashboards.sh", " ".join(demo))

    def test_signoz_0_leaves_signoz_out_on_a_small_machine(self):
        for target in ("demo", "demo-check"):
            with self.subTest(target=target):
                lines = make_dry_run(target, "SIGNOZ=0")
                self.assertIn(f"{ONE_STACK} up -d --scale signoz=0", lines)
                self.assertNotIn("import-dashboards.sh", " ".join(lines))

    def test_demo_down_removes_the_containers_of_every_profile_and_the_data(self):
        down = [line for line in make_dry_run("demo-down") if " down " in line]
        self.assertEqual(len(down), 1, down)
        self.assertTrue(
            down[0].startswith(f"{ONE_STACK} --profile forecast down -v"), down
        )


# The one network of the stack: the default network of the project.
DEFAULT_NETWORK = "  default:\n    name: tumult-demo\n"


def run_start(*args, with_aqe=False):
    """Run start.sh from a copy of the repository root with a docker that
    only logs its calls."""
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
        docker.write_text('#!/bin/sh\necho "docker $*" >> "$STUB_LOG"\n')
        docker.chmod(0o755)
        log = root / "calls.log"
        log.write_text("")
        result = subprocess.run(
            ["sh", str(repo / "start.sh"), *args],
            env={
                **os.environ,
                "PATH": f"{stub}:{os.environ['PATH']}",
                "STUB_LOG": str(log),
            },
            capture_output=True,
            text=True,
            timeout=10,
        )
        return result, log.read_text()


class LabTests(unittest.TestCase):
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
        self.assertIn("status", result.stdout.split("Available:", 1)[1])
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
        scrape = (ROOT / "docker/prometheus.yml").read_text()
        self.assertIn('targets: ["tumult-collector:8889"]', scrape)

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

    def test_dashboard_import_signs_in_on_signoz_0_87(self):
        result, requests = import_dashboards("v1")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        login = [body for path, _, body in requests if path == "/api/v1/login"]
        self.assertEqual(
            login, [{"email": "you@example.com", "password": 'a "quoted" pass'}]
        )
        self.assert_every_dashboard_sent_with(requests, "Bearer jwt-v1")

    def test_dashboard_import_falls_back_to_the_v2_sessions_sign_in(self):
        result, requests = import_dashboards("v2")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assert_every_dashboard_sent_with(requests, "Bearer token-v2")

    def test_dashboard_import_stops_on_a_refused_sign_in(self):
        result, requests = import_dashboards("v1", password="wrong")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not exist", result.stderr)
        self.assertFalse([r for r in requests if r[0] == "/api/v1/dashboards"])

    def test_dashboard_import_says_when_no_sign_in_endpoint_answers(self):
        result, requests = import_dashboards("none")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no sign-in endpoint", result.stderr)
        self.assertNotIn("<!doctype", result.stderr)
        self.assertFalse([r for r in requests if r[0] == "/api/v1/dashboards"])

    def assert_every_dashboard_sent_with(self, requests, token):
        dashboards = sorted((ROOT / "docker/signoz/dashboards").glob("*.json"))
        posts = [r for r in requests if r[0] == "/api/v1/dashboards"]
        self.assertEqual(len(posts), len(dashboards))
        for _, authorization, _ in posts:
            self.assertEqual(authorization, token)


PAGE = b"<!doctype html><html><body>SigNoz</body></html>"


def import_dashboards(sign_in, password='a "quoted" pass'):
    """Run the import against a stand-in SigNoz on 127.0.0.1. sign_in names
    the endpoint that answers in JSON: "v1" (/api/v1/login, as SigNoz
    0.87), "v2" (/api/v2/sessions/email_password) or "none". Other paths
    answer with the web page, as SigNoz does for a route it does not have."""
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            length = int(self.headers.get("Content-Length", 0))
            raw = self.rfile.read(length)
            body = None if self.path == "/api/v1/dashboards" else json.loads(raw)
            requests.append((self.path, self.headers.get("Authorization"), body))
            if self.path == "/api/v1/login" and sign_in == "v1":
                self.login_v1(body)
            elif self.path == "/api/v2/sessions/email_password" and sign_in == "v2":
                self.answer(
                    200, {"status": "success", "data": {"accessToken": "token-v2"}}
                )
            elif self.path == "/api/v1/login" and sign_in == "v2":
                self.answer(404, None)
            elif self.path == "/api/v1/dashboards":
                good = self.headers.get("Authorization") in (
                    "Bearer jwt-v1",
                    "Bearer token-v2",
                )
                self.answer(
                    201 if good else 401, {"status": "success" if good else "error"}
                )
            else:
                self.answer(200, None)

        def login_v1(self, body):
            if body["password"] != 'a "quoted" pass':
                error = {
                    "code": "invalid_input",
                    "message": "user with email: x does not exist",
                }
                self.answer(400, {"status": "error", "error": error})
                return
            jwt = {"accessJwt": "jwt-v1", "accessJwtExpiry": 0, "refreshJwt": "r"}
            self.answer(200, {"status": "success", "data": {**jwt, "userId": "u1"}})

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
                "SIGNOZ_EMAIL": "you@example.com",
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
        page = (ROOT / "docs/get-started/other-ways-to-run.md").read_text()
        self.assertIn("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD", page)
        for name in ("docs/get-started/other-ways-to-run.md", ".env.example"):
            text = (ROOT / name).read_text()
            with self.subTest(file=name):
                self.assertIn("12 characters", text)
                self.assertIn("20 characters", text)


if __name__ == "__main__":
    unittest.main()
