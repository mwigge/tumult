#!/usr/bin/env python3
"""labs/journey/run.sh: the walk of the first-time journey that make
lab-check runs. Here without a browser: its arguments, the stack it takes,
the addresses its browser may reach, what it asks of Krönika, and its steps
against the docs page "Your first hour with Tumult"."""

import contextlib
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RUN = ROOT / "labs/journey/run.sh"
WALK = ROOT / "labs/journey/walk.py"
DOCS = ROOT / "docs/get-started/first-hour.md"
ADMIN = "kro_admin_token_of_the_journey_tests"


def load_walk():
    """labs/journey/walk.py as a module, with no browser."""
    spec = importlib.util.spec_from_file_location("journey_walk", WALK)
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


walk = load_walk()


def run(*args, env=None):
    """Run run.sh with this Python as LAB_BROWSER_PYTHON and `env`, and
    nothing else of the environment of the tests."""
    environ = {
        "PATH": os.environ["PATH"],
        "LAB_BROWSER_PYTHON": sys.executable,
        "NO_PROXY": "*",
        **(env or {}),
    }
    return subprocess.run(
        ["sh", str(RUN), *args],
        cwd=ROOT,
        env=environ,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def env_file(directory, text):
    path = Path(directory) / ".env"
    path.write_text(text)
    return str(path)


class Krönika(BaseHTTPRequestHandler):
    """A stand-in Krönika: the user routes that admin calls."""

    def log_message(self, *args):
        return

    def answer(self, status, value):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.server.seen.append(("GET", self.path, None, self.headers["Authorization"]))
        self.answer(200, {"users": self.server.users})

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        body = json.loads(self.rfile.read(length) or b"{}")
        self.server.seen.append(
            ("POST", self.path, body, self.headers["Authorization"])
        )
        if self.path == "/api/users":
            self.server.users.append({"id": "u-new", "username": body["username"]})
            self.answer(201, {"id": "u-new", "username": body["username"]})
            return
        self.answer(200, {"ok": True})


def gone(pid):
    """Whether the process `pid` has ended, within a few seconds."""
    for _ in range(50):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
        if (
            Path(f"/proc/{pid}/stat").is_file()
            and ") Z " in Path(f"/proc/{pid}/stat").read_text()
        ):
            return True
        time.sleep(0.1)
    return False


def stand_in(users):
    server = ThreadingHTTPServer(("127.0.0.1", 0), Krönika)
    server.users, server.seen = list(users), []
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


class JourneyTests(unittest.TestCase):
    def test_it_lists_the_steps_of_the_journey_in_order_without_a_browser(self):
        listed = run("--list")
        self.assertEqual(listed.returncode, 0, listed.stderr)
        names = [
            line.split(" ", 2)[1].rstrip(":") for line in listed.stdout.splitlines()
        ]
        self.assertEqual(
            names,
            [
                "shell",
                "tour",
                "tour-run",
                "kronika-sign-in",
                "kronika-new-password",
                "kronika-run",
                "back-to-tour",
                "chaos",
                "chaos-predict",
                "chaos-run",
                "chaos-verdict",
                "chaos-kronika",
                "reset",
                "next",
            ],
        )
        self.assertEqual(
            listed.stdout.splitlines()[2],
            "03 tour-run: Run the first lesson: it asks, and waits for a person",
        )

    def test_every_step_has_an_action_and_a_name_of_its_own(self):
        names = [step.name for step in walk.STEPS]
        self.assertEqual(len(names), len(set(names)))
        self.assertEqual(set(walk.ACTIONS), set(names))

    def test_a_wrong_argument_stops_with_the_usage(self):
        for args, said in (
            (("--theme", "blue"), "argument --theme: invalid choice"),
            (("--width", "800"), "argument --width: invalid choice"),
            (("--timeout", "0"), "--timeout must be 1 second or more"),
            (("--nope",), "unrecognized arguments: --nope"),
        ):
            with self.subTest(args=args):
                refused = run(*args)
                self.assertEqual(refused.returncode, 2)
                self.assertIn("usage: labs/journey/run.sh", refused.stderr)
                self.assertIn(said, refused.stderr)

    def test_it_names_each_setting_that_make_lab_check_gives_when_they_are_missing(
        self,
    ):
        refused = run()
        self.assertEqual(refused.returncode, 2)
        self.assertIn(
            "The journey cannot start: Set LAB_SHELL_URL, KRONIKA_URL, LAB_ENV_FILE. "
            "make lab-check sets them for the stack it started.",
            refused.stderr,
        )

    def test_it_takes_addresses_of_this_machine_only(self):
        with tempfile.TemporaryDirectory() as directory:
            env = {
                "LAB_SHELL_URL": "http://192.168.1.10:8088",
                "KRONIKA_URL": "http://127.0.0.1:14318",
                "LAB_ENV_FILE": env_file(
                    directory, f"KRONIKA_BOOTSTRAP_TOKEN={ADMIN}\n"
                ),
            }
            refused = run(env=env)
            self.assertEqual(refused.returncode, 2)
            self.assertIn(
                "LAB_SHELL_URL must be an address of this machine, such as "
                "http://127.0.0.1:8088, not 'http://192.168.1.10:8088'.",
                refused.stderr,
            )
            refused = run(env={**env, "LAB_SHELL_URL": "http://127.0.0.1:8088/chaos/"})
            self.assertEqual(refused.returncode, 2)
            self.assertIn("LAB_SHELL_URL must name the address only", refused.stderr)

    def test_it_needs_the_token_of_admin_in_the_env_file(self):
        with tempfile.TemporaryDirectory() as directory:
            refused = run(
                env={
                    "LAB_SHELL_URL": "http://127.0.0.1:8088",
                    "KRONIKA_URL": "http://127.0.0.1:14318",
                    "LAB_ENV_FILE": env_file(directory, "SIGNOZ=1\n"),
                }
            )
        self.assertEqual(refused.returncode, 2)
        self.assertIn(
            "has no KRONIKA_BOOTSTRAP_TOKEN. Start the stack with make demo.",
            refused.stderr,
        )

    def test_it_says_when_its_python_has_no_playwright(self):
        with tempfile.TemporaryDirectory() as directory:
            fake = Path(directory) / "fake" / "playwright"
            fake.mkdir(parents=True)
            (fake / "__init__.py").write_text("")
            (fake / "sync_api.py").write_text("raise ImportError('no sync_api here')\n")
            refused = run(
                env={
                    "PYTHONPATH": str(fake.parent),
                    "LAB_SHELL_URL": "http://127.0.0.1:8088",
                    # Nothing answers here: the walk asks Krönika nothing
                    # before it has a browser.
                    "KRONIKA_URL": "http://127.0.0.1:9",
                    "LAB_ENV_FILE": env_file(
                        directory, f"KRONIKA_BOOTSTRAP_TOKEN={ADMIN}\n"
                    ),
                }
            )
        self.assertEqual(refused.returncode, 2)
        self.assertIn(
            "The journey needs a Python with playwright and its Chromium: set "
            "LAB_BROWSER_PYTHON to one",
            refused.stderr,
        )

    def test_it_says_when_its_python_is_not_a_program(self):
        refused = run("--list", env={"LAB_BROWSER_PYTHON": "/no/such/python"})
        self.assertEqual(refused.returncode, 2)
        self.assertIn(
            "The journey needs a Python with playwright: LAB_BROWSER_PYTHON "
            "(/no/such/python) is not a program.",
            refused.stderr,
        )

    def test_the_browser_reaches_the_shell_and_krönika_of_the_stack_only(self):
        stack = walk.Stack("http://127.0.0.1:8088", "http://127.0.0.1:14318", ADMIN)
        for url in (
            "http://127.0.0.1:8088/",
            "http://localhost:8088/chaos/api/status",
            "http://localhost:14318/experiments/run-1?lab=x",
            "http://127.0.0.1:14318/api/me",
            "data:image/png;base64,AAAA",
        ):
            with self.subTest(url=url):
                self.assertTrue(stack.reaches(url))
        for url in (
            "http://127.0.0.1:3301/",
            "http://127.0.0.1:8080/orders",
            "https://fonts.googleapis.com/css",
            "http://192.168.1.10:8088/",
            "http://localhost.example.com:8088/",
            "https://127.0.0.1:8088/",
            "file:///etc/passwd",
        ):
            with self.subTest(url=url):
                self.assertFalse(stack.reaches(url))

    def test_a_run_link_must_go_to_this_krönika_and_name_the_lab(self):
        state = walk.State(
            walk.Stack("http://127.0.0.1:8088", "http://127.0.0.1:14318", ADMIN),
            walk.Walk("light", 1440),
            "",
            None,
        )
        lab = "http://127.0.0.1:8088/tour/"
        good = "http://localhost:14318/experiments/run-1?lab=http%3A%2F%2F127.0.0.1%3A8088%2Ftour%2F"
        self.assertEqual(walk.run_link(state, good, lab), "run-1")
        for href, said in (
            (None, "no link to the run"),
            (good.replace("14318", "24318"), "another Krönika"),
            ("http://localhost:14318/experiments?lab=x", "not the page of a run"),
            ("http://localhost:14318/experiments/run-1", "does not name the lab"),
            (good.replace("tour", "chaos"), "does not name the lab"),
        ):
            with self.subTest(href=href):
                with self.assertRaises(walk.StepFailed) as failed:
                    walk.run_link(state, href, lab)
                self.assertIn(said, str(failed.exception))

    def test_the_request_link_must_go_to_the_page_of_a_run_of_this_krönika(self):
        state = walk.State(
            walk.Stack("http://127.0.0.1:8088", "http://127.0.0.1:14318", ADMIN),
            walk.Walk("light", 1440),
            "",
            None,
        )
        good = "http://localhost:14318/runs/request-1"
        self.assertEqual(walk.request_path(state, good), "/runs/request-1")
        for href, said in (
            (None, "no link to the request"),
            (good.replace("14318", "24318"), "another Krönika"),
            ("http://localhost:14318/approvals", "not the page of a run"),
        ):
            with self.subTest(href=href):
                with self.assertRaises(walk.StepFailed) as failed:
                    walk.request_path(state, href)
                self.assertIn(said, str(failed.exception))

    def test_it_reads_the_env_file_as_make_lab_check_does(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(
                env_file(
                    directory,
                    "KRONIKA_BOOTSTRAP_TOKEN=old\nX=1\nKRONIKA_BOOTSTRAP_TOKEN=new\n",
                )
            )
            self.assertEqual(walk.env_value(path, "KRONIKA_BOOTSTRAP_TOKEN"), "new")
            self.assertEqual(walk.env_value(path, "LAB_LEARNER_PASSWORD"), "")

    def test_each_walk_is_a_theme_at_a_width_the_wide_ones_first(self):
        self.assertEqual(
            [walk_.name for walk_ in walk.walks_of(walk.THEMES, walk.WIDTHS)],
            ["light, 1440 px", "dark, 1440 px", "light, 390 px", "dark, 390 px"],
        )
        self.assertEqual(
            walk.shot_name("dark", 390, 3, "tour-run"), "dark-390-03-tour-run.png"
        )

    def test_admin_makes_the_user_of_the_walk_once_and_disables_it_at_the_end(self):
        server = stand_in([{"id": "u-admin", "username": "admin"}])
        try:
            stack = walk.Stack(
                "http://127.0.0.1:8088", f"http://127.0.0.1:{server.server_port}", ADMIN
            )
            user = walk.journey_user(stack)
            password = walk.one_time_password(stack, user)
            self.assertEqual(walk.journey_user(stack), user)
            walk.disable(stack, user)
        finally:
            server.shutdown()
            server.server_close()
        self.assertEqual(user, "u-new")
        self.assertGreaterEqual(len(password), 12)
        # Every call goes to Krönika with the token of admin, and these are all.
        self.assertEqual({seen[3] for seen in server.seen}, {f"Bearer {ADMIN}"})
        self.assertEqual(
            [(method, path, body) for method, path, body, _ in server.seen],
            [
                ("GET", "/api/users", None),
                (
                    "POST",
                    "/api/users",
                    {
                        "username": "lab-journey",
                        "role": "admin",
                        "password": server.seen[1][2]["password"],
                    },
                ),
                ("POST", "/api/users/u-new/password", {"password": password}),
                ("POST", "/api/users/u-new/disable", {"disabled": False}),
                ("GET", "/api/users", None),
                # A user of an older walk only read: an admin approves.
                ("POST", "/api/users/u-new/role", {"role": "admin"}),
                ("POST", "/api/users/u-new/disable", {"disabled": True}),
            ],
        )

    def test_a_walk_as_admin_takes_the_password_of_the_env_file_and_asks_no_user(self):
        with tempfile.TemporaryDirectory() as directory:
            keep = Path(directory) / "admin.json"
            stack = walk.Stack("http://127.0.0.1:8088", "http://127.0.0.1:9", ADMIN)
            with self.assertRaisesRegex(walk.Unusable, "ADMIN_PASSWORD"):
                walk.admin_account(stack, keep)
            environ = {
                "LAB_SHELL_URL": "http://127.0.0.1:8088",
                "KRONIKA_URL": "http://127.0.0.1:9",
                "LAB_ENV_FILE": env_file(
                    directory,
                    f"KRONIKA_BOOTSTRAP_TOKEN={ADMIN}\n"
                    "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD=of-the-env-file\n",
                ),
            }
            account = walk.admin_account(walk.Stack.from_env(environ), keep)
            self.assertEqual(
                (account.name, account.password, account.keep),
                ("admin", "of-the-env-file", keep),
            )
            self.assertNotIn("of-the-env-file", repr(account))
            walk.keep_password(keep, "a new one")
            self.assertEqual(json.loads(keep.read_text()), {"password": "a new one"})
            self.assertEqual(keep.stat().st_mode & 0o777, 0o600)

    def test_a_walk_as_admin_is_one_walk(self):
        for argv in (["--admin", "f"], ["--admin", "f", "--theme", "light"]):
            with self.subTest(argv=argv):
                with contextlib.redirect_stderr(io.StringIO()) as said:
                    with self.assertRaises(SystemExit):
                        walk.parse(argv)
                self.assertIn("--admin walks once", said.getvalue())
        argv = ["--admin", "f", "--theme", "light", "--width", "1440"]
        self.assertEqual(walk.parse(argv).admin, Path("f"))

    def test_the_walk_stops_at_its_time_limit_names_the_step_and_disables_the_user(
        self,
    ):
        server = stand_in([{"id": "u-journey", "username": "lab-journey"}])
        with tempfile.TemporaryDirectory() as directory:
            grandchild = Path(directory) / "grandchild.pid"
            # A walk that passes its first step and hangs in the second, with
            # a process of its own, as the browser of a walk is.
            child = (
                "import subprocess, sys\n"
                "print('light, 1440 px')\n"
                "print('  ok    01 shell: Open the labs shell', flush=True)\n"
                "sleeper = subprocess.Popen(['sleep', '60'])\n"
                f"open({str(grandchild)!r}, 'w').write(str(sleeper.pid))\n"
                "sleeper.wait()\n"
            )
            stack = walk.Stack(
                "http://127.0.0.1:8088",
                f"http://127.0.0.1:{server.server_port}",
                ADMIN,
            )
            out = io.StringIO()
            started = time.monotonic()
            try:
                with contextlib.redirect_stdout(out):
                    code = walk.watch(
                        [sys.executable, "-c", child],
                        {"PATH": os.environ["PATH"]},
                        stack,
                        3,
                    )
            finally:
                server.shutdown()
                server.server_close()
            self.assertEqual(code, 1)
            self.assertLess(time.monotonic() - started, 20)
            self.assertIn("  ok    01 shell: Open the labs shell\n", out.getvalue())
            self.assertTrue(
                out.getvalue().endswith(
                    "FAIL  light, 1440 px, step 02 tour (Take the tour: its first "
                    "lesson is open): the journey took longer than 3 s, so it was "
                    "stopped\n"
                ),
                out.getvalue(),
            )
            # The whole walk stops, the process it started too.
            pid = int(grandchild.read_text())
            self.assertTrue(gone(pid), f"process {pid} of the walk still runs")
        self.assertIn(
            ("POST", "/api/users/u-journey/disable", {"disabled": True}),
            [(method, path, body) for method, path, body, _ in server.seen],
        )

    def test_the_watch_gives_the_exit_code_of_the_walk(self):
        stack = walk.Stack("http://127.0.0.1:8088", "http://127.0.0.1:9", ADMIN)
        for code in (0, 1, 2):
            with self.subTest(code=code):
                with contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(
                        walk.watch(
                            [sys.executable, "-c", f"raise SystemExit({code})"],
                            {"PATH": os.environ["PATH"]},
                            stack,
                            30,
                        ),
                        code,
                    )

    def test_the_docs_page_has_a_picture_place_for_each_step(self):
        text = DOCS.read_text()
        for number, step in enumerate(walk.STEPS, 1):
            with self.subTest(step=step.name):
                self.assertIn(walk.shot_name("light", 1440, number, step.name), text)
        readme = (ROOT / "README.md").read_text()
        self.assertIn("(docs/get-started/first-hour.md)", readme)

    def test_make_lab_check_runs_the_journey_with_the_stack_it_started(self):
        source = (ROOT / "scripts/lab-check.py").read_text()
        self.assertIn('JOURNEY = REPO / "labs/journey/run.sh"', source)
        for name in ("LAB_SHELL_URL", "KRONIKA_URL", "LAB_ENV_FILE"):
            with self.subTest(name=name):
                self.assertIn(f'"{name}"', source)


if __name__ == "__main__":
    unittest.main()
