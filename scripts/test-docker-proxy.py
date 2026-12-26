#!/usr/bin/env python3
"""Checks of docker/docker-proxy/proxy.py, the one service of the demo stack
that holds the Docker socket.

A stand-in for Docker answers on a Unix socket in a temp folder and keeps
what it was asked. The proxy runs before it on loopback. Nothing here
reaches a real Docker.
"""

import contextlib
import http.client
import importlib.util
import io
import json
import os
import re
import socket
import socketserver
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "docker/docker-proxy/proxy.py"
POLICY = ROOT / "docker/policies/demo.toon"
COMPOSE = ROOT / "docker/docker-compose.labs.yml"
EXEC = "ab" * 32
OUTPUT = b"\x01\x00\x00\x00\x00\x00\x00\x02t\n"
READY = ["pg_isready", "-U", "demo"]


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


proxy = load(SCRIPT, "docker_proxy")


class StandInDocker(BaseHTTPRequestHandler):
    """Docker as the proxy meets it: a ping, a container, an exec with its
    output, and the changes of a container. The server says what fails."""

    protocol_version = "HTTP/1.1"

    def do_GET(self):  # noqa: N802 - the name http.server calls
        self.answer()

    do_HEAD = do_POST = do_GET

    def answer(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        path = self.path.split("?", 1)[0]
        if path != "/_ping":
            self.server.asked.append(
                (self.command, self.path, json.loads(body) if body else None)
            )
        if path in self.server.slow:
            # As a stop whose container takes its time, until the proxy leaves.
            self.connection.recv(1)
            self.server.left.release()
            self.close_connection = True
        elif path in self.server.fails:
            self.say(self.server.fails[path], {"message": "as the test asks"})
        elif path.endswith("/_ping"):
            self.say(200, "OK")
        elif path.endswith("/exec"):
            self.say(201, {"Id": EXEC})
        elif path.endswith("/start") and "/exec/" in path:
            self.wfile.write(
                b"HTTP/1.1 101 UPGRADED\r\nConnection: Upgrade\r\n"
                b"Upgrade: tcp\r\n\r\n" + OUTPUT
            )
            if self.server.silent:
                # Quiet for a while, or until the proxy leaves.
                self.connection.settimeout(self.server.silent)
                try:
                    self.connection.recv(1)
                    self.server.left.release()
                except TimeoutError:
                    self.wfile.write(OUTPUT)
            self.close_connection = True
        elif path.endswith("/json"):
            self.say(200, {"State": {"Status": "running"}, "ExitCode": 0})
        else:
            self.say(204, None)

    def say(self, status, body):
        data = b"" if body is None else json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Api-Version", "1.41")
        if status != 204:
            self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(data)

    def address_string(self):
        return "a Unix socket"

    def log_message(self, *args):
        pass


class UnixServer(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True


class ProxyTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.socket = str(Path(folder.name) / "docker.sock")
        self.docker = UnixServer(self.socket, StandInDocker)
        self.docker.asked = []
        self.docker.fails = {}
        self.docker.slow = set()
        self.docker.silent = 0
        # One for each connection that the proxy closed before its answer.
        self.docker.left = threading.Semaphore(0)
        self.proxy = proxy.Proxy(("127.0.0.1", 0), self.socket)
        self.port = self.proxy.server_address[1]
        self.base = f"http://127.0.0.1:{self.port}"
        self.log = io.StringIO()
        quiet = contextlib.redirect_stderr(self.log)
        quiet.__enter__()
        self.addCleanup(quiet.__exit__, None, None, None)
        for server in (self.docker, self.proxy):
            threading.Thread(
                target=server.serve_forever, args=(0.01,), daemon=True
            ).start()
            self.addCleanup(server.server_close)
            self.addCleanup(server.shutdown)

    def call(self, method, path, body=None, headers=None):
        """The status and the body that the proxy answers."""
        client = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        self.addCleanup(client.close)
        data = json.dumps(body) if isinstance(body, dict) else body
        client.request(method, path, data, headers or {})
        answer = client.getresponse()
        return answer.status, answer.read()

    def refused(self, method, path, body=None, headers=None, status=403):
        """The proxy refuses the call, and Docker never sees it."""
        with self.subTest(call=f"{method} {path}", body=body):
            before = list(self.docker.asked)
            got, said = self.call(method, path, body, headers)
            self.assertEqual(got, status, said)
            self.assertIn("the Docker proxy of the demo refuses", said.decode())
            self.assertEqual(self.docker.asked, before)

    def metrics(self, calls):
        """The metrics once they count `calls` calls: the proxy counts a call
        after its answer, so a slow machine may read them too early."""
        end = time.monotonic() + 5
        while True:
            text = self.call("GET", "/metrics")[1].decode()
            counted = sum(map(int, re.findall(r"\} (\d+)", text)))
            if counted >= calls or time.monotonic() > end:
                return text
            time.sleep(0.01)

    def make_exec(self, name="demo-postgres", **more):
        body = {"AttachStdout": True, "AttachStderr": True, "Cmd": READY, **more}
        return self.call("POST", f"/v1.41/containers/{name}/exec", body)

    def test_each_change_the_demo_steps_make_reaches_docker_as_it_was(self):
        calls = [
            "/v1.41/containers/demo-postgres/pause",
            "/v1.41/containers/demo-postgres/unpause",
            "/v1.41/containers/demo-app/kill?signal=SIGSTOP",
            "/v1.41/containers/demo-app/kill?signal=SIGCONT",
            "/v1.41/containers/demo-postgres/stop?t=10",
            "/v1.51/containers/demo-postgres/stop?signal=SIGINT&t=10",
            "/v1.41/containers/demo-postgres/start",
            "/v1.41/containers/demo-postgres-standby/restart?t=10",
        ]
        for path in calls:
            with self.subTest(path=path):
                self.assertEqual(self.call("POST", path), (204, b""))
        self.assertEqual(self.docker.asked, [("POST", path, None) for path in calls])

    def test_a_step_reads_the_state_of_a_container(self):
        status, body = self.call("GET", "/v1.41/containers/demo-app/json")
        self.assertEqual(status, 200)
        self.assertEqual(json.loads(body)["State"]["Status"], "running")

    def test_a_client_finds_the_version_of_docker_with_a_ping(self):
        client = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        self.addCleanup(client.close)
        client.request("HEAD", "/_ping")
        answer = client.getresponse()
        self.assertEqual((answer.status, answer.headers["Api-Version"]), (200, "1.41"))

    def test_a_query_in_a_database_container_gives_its_output(self):
        status, made = self.make_exec()
        self.assertEqual((status, json.loads(made)["Id"]), (201, EXEC))
        with socket.create_connection(("127.0.0.1", self.port), timeout=10) as client:
            body = b'{"Detach":false,"Tty":false}'
            client.sendall(
                f"POST /v1.41/exec/{EXEC}/start HTTP/1.1\r\nHost: docker\r\n"
                "Connection: Upgrade\r\nUpgrade: tcp\r\n"
                f"Content-Length: {len(body)}\r\n\r\n".encode() + body
            )
            # The Docker CLI closes its side at once: it has no input.
            client.shutdown(socket.SHUT_WR)
            got = b""
            while chunk := client.recv(4096):
                got += chunk
        head, _, frames = got.partition(b"\r\n\r\n")
        self.assertTrue(head.startswith(b"HTTP/1.1 101 "), got)
        # On a slow machine the call lasts long enough for the empty frames
        # the proxy sends while a query is silent. The CLI shows none.
        self.assertEqual(frames.replace(proxy.EMPTY_FRAME, b""), OUTPUT)
        status, body = self.call("GET", f"/v1.41/exec/{EXEC}/json")
        self.assertEqual((status, json.loads(body)["ExitCode"]), (200, 0))
        self.assertEqual(
            self.docker.asked[0],
            (
                "POST",
                "/v1.41/containers/demo-postgres/exec",
                {"AttachStdout": True, "AttachStderr": True, "Cmd": READY},
            ),
        )

    def start_exec(self):
        """A client that started an exec, and what it got of the head."""
        client = socket.create_connection(("127.0.0.1", self.port), timeout=10)
        self.addCleanup(client.close)
        client.sendall(
            f"POST /v1.41/exec/{EXEC}/start HTTP/1.1\r\nHost: docker\r\n"
            "Connection: Upgrade\r\nUpgrade: tcp\r\n"
            "Content-Length: 2\r\n\r\n{}".encode()
        )
        got = b""
        while not got.endswith(OUTPUT):
            got += client.recv(4096)
        return client

    def assert_left(self, count):
        """Docker sees the proxy close `count` connections, in good time."""
        for _ in range(count):
            self.assertTrue(self.docker.left.acquire(timeout=5), "a call is held")

    def test_a_client_that_leaves_a_silent_exec_holds_nothing(self):
        self.docker.silent = 60
        self.make_exec()
        with mock.patch.object(proxy, "PROBE_S", 0.05):
            clients = [self.start_exec() for _ in range(proxy.MAX_CALLS)]
            for client in clients:
                client.close()
            self.assert_left(len(clients))
        self.assertEqual(self.call("GET", "/v1.41/containers/demo-app/json")[0], 200)

    def test_a_client_that_leaves_a_slow_stop_holds_nothing(self):
        path = "/v1.41/containers/demo-postgres/stop"
        self.docker.slow.add(path)
        for _ in range(3):
            client = socket.create_connection(("127.0.0.1", self.port), timeout=10)
            client.sendall(f"POST {path} HTTP/1.1\r\nHost: docker\r\n\r\n".encode())
            while not self.docker.asked:
                pass
            client.close()
            self.assert_left(1)
            self.docker.asked.clear()
        text = self.metrics(3)
        # Docker did not fail these calls.
        self.assertIn('outcome="failed"} 0', text)
        self.assertIn('outcome="left"} 3', text)

    def test_a_quiet_query_gives_its_output_to_a_client_with_no_input(self):
        # The Docker CLI closes its side at once, so the end of what a client
        # sends does not mean that it left. The proxy asks with empty frames
        # of output, which hold no byte of it.
        self.docker.silent = 0.5
        self.make_exec()
        with mock.patch.object(proxy, "PROBE_S", 0.05):
            client = self.start_exec()
            client.shutdown(socket.SHUT_WR)
            got = b""
            while chunk := client.recv(4096):
                got += chunk
        self.assertTrue(got.endswith(OUTPUT), got)
        empty = got[: -len(OUTPUT)]
        self.assertGreater(len(empty), 0)
        self.assertEqual(empty, proxy.EMPTY_FRAME * (len(empty) // 8))

    def test_output_that_stops_half_way_through_a_frame_is_given_up(self):
        self.docker.silent = 60
        self.make_exec()
        half = OUTPUT[:9]
        with (
            mock.patch.object(proxy, "PROBE_S", 0.05),
            mock.patch.object(proxy, "HALF_S", 0.2),
            mock.patch.dict(globals(), OUTPUT=half),
        ):
            client = self.start_exec()
            self.assert_left(1)
        self.assertNotIn(proxy.EMPTY_FRAME, client.recv(4096))

    def test_no_empty_frame_goes_into_the_middle_of_a_frame(self):
        frames = proxy.Frames()
        self.assertTrue(frames.whole)
        for part, whole in [
            (OUTPUT[:3], False),
            (OUTPUT[3:8], False),
            (OUTPUT[8:9], False),
            (OUTPUT[9:], True),
            (OUTPUT + OUTPUT, True),
            (OUTPUT + OUTPUT[:9], False),
            (OUTPUT[9:] + proxy.EMPTY_FRAME, True),
        ]:
            frames.add(part)
            self.assertEqual(frames.whole, whole, part)

    def test_one_call_too_many_is_told_so_and_the_health_is_answered(self):
        self.docker.silent = 60
        self.make_exec()
        clients = [self.start_exec() for _ in range(proxy.MAX_CALLS)]
        status, body = self.call("GET", "/v1.41/containers/demo-app/json")
        self.assertEqual(status, 503)
        self.assertIn(b"too many calls at one time", body)
        self.assertEqual(self.call("GET", "/health"), (200, b'{"message": "ok"}'))
        self.assertEqual(self.printed(proxy.status)[0], 0)
        clients[0].close()
        self.assert_left(1)
        self.assertEqual(self.call("GET", "/v1.41/containers/demo-app/json")[0], 200)

    def test_connections_that_ask_nothing_do_not_use_up_the_threads(self):
        before = threading.active_count()
        idle = [
            socket.create_connection(("127.0.0.1", self.port), timeout=10)
            for _ in range(proxy.MAX_CONNECTIONS + 20)
        ]
        for client in idle:
            self.addCleanup(client.close)
        # The last ones got their answer without a thread.
        self.assertIn(b"503", idle[-1].recv(4096))
        self.assertLessEqual(threading.active_count() - before, proxy.MAX_CONNECTIONS)
        # The container has room for them, its health check and its init.
        limit = int(
            re.search(
                r"pids: (\d+)", COMPOSE.read_text().split("  docker-proxy:\n", 1)[1]
            )[1]
        )
        self.assertLess(proxy.MAX_CALLS, proxy.MAX_CONNECTIONS)
        self.assertLessEqual(proxy.MAX_CONNECTIONS + 10, limit)

    def test_a_machine_with_no_thread_left_says_that_it_is_busy(self):
        full = mock.patch.object(
            threading.Thread, "start", side_effect=RuntimeError("can't start")
        )
        with full, socket.create_connection(("127.0.0.1", self.port), 10) as client:
            self.assertIn(b"503", client.recv(4096))
        self.assertEqual(self.call("GET", "/health")[0], 200)

    def test_an_exec_that_docker_does_not_start_says_why(self):
        self.make_exec()
        self.docker.fails[f"/v1.41/exec/{EXEC}/start"] = 409
        status, body = self.call(
            "POST", f"/v1.41/exec/{EXEC}/start", {"Detach": False, "Tty": False}
        )
        self.assertEqual(
            (status, json.loads(body)["message"]), (409, "as the test asks")
        )

    def test_no_call_makes_changes_or_removes_what_docker_holds(self):
        for method, path in [
            ("POST", "/v1.41/containers/create"),
            ("POST", "/v1.41/containers/create?name=demo-app"),
            ("DELETE", "/v1.41/containers/demo-app"),
            ("POST", "/v1.41/containers/demo-app/update"),
            ("POST", "/v1.41/containers/demo-app/rename?name=x"),
            ("POST", "/v1.41/containers/demo-app/attach"),
            ("PUT", "/v1.41/containers/demo-app/archive"),
            ("POST", "/v1.41/containers/prune"),
            ("POST", "/v1.41/commit?container=demo-app"),
            ("POST", "/v1.41/build"),
            ("POST", "/v1.41/images/create?fromImage=alpine"),
            ("DELETE", "/v1.41/images/alpine"),
            ("POST", "/v1.41/volumes/create"),
            ("POST", "/v1.41/networks/create"),
            ("POST", "/v1.41/networks/tumult-demo/disconnect"),
            ("POST", "/v1.41/swarm/init"),
            ("POST", "/v1.41/services/create"),
            ("POST", "/v1.41/plugins/pull"),
            ("POST", "/v1.41/secrets/create"),
        ]:
            self.refused(method, path)
            if method == "POST":
                self.refused(method, path, {})

    def test_reads_of_other_things_are_refused_too(self):
        self.refused("GET", "/v1.41/containers/json")
        self.refused("GET", "/v1.41/containers/demo-app/archive")
        # A 404: `docker inspect` of a container that is gone then says so.
        for path in ("/info", "/version", "/images/demo-app/json", "/volumes/demo-app"):
            self.refused("GET", f"/v1.41{path}", status=404)

    def test_no_other_container_is_reached(self):
        for name in ("tumult-kronika-tumultd", "demo-docker-proxy", "demo-mcp", EXEC):
            self.refused("GET", f"/v1.41/containers/{name}/json")
            self.refused("POST", f"/v1.41/containers/{name}/pause")
            self.refused("POST", f"/v1.41/containers/{name}/exec", {"Cmd": READY})

    def test_a_path_or_a_query_in_another_form_is_refused(self):
        for path in [
            "/v1.41/containers/demo-app/../create",
            "/v1.41/containers/demo-app%2f..%2fcreate",
            "//v1.41/containers/create",
            "/v1.41/containers/demo-app/pause/",
            "/v1.41/containers/demo-app/pause?x=1",
            "/v1.41/containers/demo-app/kill?signal=KILL&signal=TERM",
            "/v1.41/containers/demo-app/kill?signal=KILL%0d%0aHost:x",
            "/v1.41/containers/demo-app/stop?t=ten",
            "http://docker/v1.41/containers/demo-app/pause",
        ]:
            self.refused("POST", path)
        self.refused("POST", "/v1.41/containers/demo-app/start", {"HostConfig": {}})

    def test_an_exec_runs_a_database_client_with_no_more_rights(self):
        path = "/v1.41/containers/demo-postgres/exec"
        for body in [
            {"Cmd": ["sh", "-c", "id"]},
            {"Cmd": ["/bin/psql"]},
            {"Cmd": []},
            {"Cmd": "psql"},
            {"Cmd": ["psql", 1]},
            {},
            {"Cmd": READY, "Privileged": True},
            {"Cmd": READY, "User": "root"},
            {"Cmd": READY, "Env": ["PGHOST=x"]},
            {"Cmd": READY, "WorkingDir": "/"},
            {"Cmd": READY, "AttachStdin": True},
            {"Cmd": READY, "Tty": True},
        ]:
            self.refused("POST", path, body)
        self.refused("POST", path, "no json", status=400)
        self.refused("POST", path, "[]", status=400)
        # demo-app is no database: no step runs a program in it.
        self.refused("POST", "/v1.41/containers/demo-app/exec", {"Cmd": READY})

    def test_docker_sees_only_what_the_proxy_checked(self):
        self.make_exec(Privileged=False, User="", Env=None, ConsoleSize=[1, 2])
        self.assertEqual(
            self.docker.asked[0][2],
            {"AttachStdout": True, "AttachStderr": True, "Cmd": READY},
        )

    def test_only_an_exec_the_proxy_made_is_started_or_read(self):
        start = {"Detach": False, "Tty": False}
        self.refused("POST", f"/v1.41/exec/{EXEC}/start", start)
        self.refused("GET", f"/v1.41/exec/{EXEC}/json")
        self.make_exec()
        self.refused("POST", f"/v1.41/exec/{EXEC}/start", {"Detach": True})
        self.refused("POST", f"/v1.41/exec/{EXEC}/start", {"Tty": True})
        self.refused("POST", f"/v1.41/exec/{EXEC}/resize", start)

    def test_it_forgets_the_oldest_exec_when_there_are_too_many(self):
        execs = proxy.Execs()
        for number in range(proxy.MAX_EXECS + 1):
            execs.add(str(number))
        self.assertNotIn("0", execs)
        self.assertIn("1", execs)
        self.assertIn(str(proxy.MAX_EXECS), execs)

    def test_a_call_of_a_web_page_and_a_body_with_no_length_are_refused(self):
        path = "/v1.41/containers/demo-app/pause"
        self.refused("POST", path, headers={"Origin": "http://example.test"})
        self.refused("POST", path, headers={"Transfer-Encoding": "chunked"}, status=411)
        self.refused("POST", path, headers={"Content-Length": "x"}, status=400)
        too_long = {"Content-Length": str(proxy.MAX_BODY + 1)}
        self.refused("POST", path, headers=too_long, status=413)

    def test_a_refusal_is_one_line_of_the_log(self):
        self.call("POST", "/v1.41/containers/create", {})
        lines = self.log.getvalue().splitlines()
        self.assertEqual(len(lines), 1, lines)
        self.assertIn("refused", lines[0])
        self.assertIn("/v1.41/containers/create", lines[0])

    def test_the_counts_tell_answered_refused_and_failed_calls_apart(self):
        broken = "/v1.41/containers/demo-app/pause"
        self.docker.fails[broken] = 500
        self.call("GET", "/_ping")
        self.call("GET", "/v1.41/containers/demo-app/json")
        self.call("POST", "/v1.41/containers/create")
        self.assertEqual(self.call("POST", broken)[0], 500)
        text = self.metrics(3)
        found = dict(re.findall(r'outcome="(\w+)"\} (\d+)', text))
        self.assertEqual(
            found, {"answered": "1", "refused": "1", "failed": "1", "left": "0"}
        )

    def test_a_docker_that_does_not_answer_is_a_failed_call_and_no_health(self):
        self.assertEqual(self.call("GET", "/health"), (200, b'{"message": "ok"}'))
        Path(self.socket).unlink()
        status, body = self.call("POST", "/v1.41/containers/demo-app/pause")
        self.assertEqual(status, 502)
        self.assertIn(b"got no answer", body)
        self.assertEqual(self.call("GET", "/health")[0], 503)
        self.assertIn('"failed"} 1', self.metrics(1))

    def printed(self, command):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = command(self.base)
        return code, out.getvalue().strip()

    def test_the_status_line_says_the_health_the_calls_and_the_slo(self):
        self.assertEqual(self.printed(proxy.health), (0, "ok"))
        code, line = self.printed(proxy.status)
        self.assertEqual(code, 0)
        self.assertIn("up; 0 of 0 calls answered (100.0 %, SLO 99 %, met)", line)
        self.call("GET", "/v1.41/containers/demo-app/json")
        self.docker.fails["/v1.41/containers/demo-app/pause"] = 500
        self.call("POST", "/v1.41/containers/demo-app/pause")
        self.metrics(2)
        code, line = self.printed(proxy.status)
        self.assertEqual(code, 1)
        self.assertIn("up; 1 of 2 calls answered (50.0 %, SLO 99 %, missed)", line)

    def test_the_health_command_fails_when_docker_or_the_proxy_is_down(self):
        Path(self.socket).unlink()
        code, line = self.printed(proxy.health)
        self.assertEqual(code, 1)
        self.assertIn("Docker does not answer", line)
        code, line = self.printed(proxy.status)
        self.assertEqual(code, 1)
        self.assertIn("docker-proxy: down: Docker does not answer", line)
        self.proxy.shutdown()
        self.proxy.server_close()
        code, line = self.printed(proxy.health)
        self.assertEqual(code, 1)
        self.assertIn("the proxy does not answer", line)

    def test_a_socket_of_another_group_is_named_in_the_health_line(self):
        # Root opens every socket, so this holds for another user only.
        self.assertNotEqual(os.geteuid(), 0, "run this test as a user")
        os.chmod(self.socket, 0)
        code, line = self.printed(proxy.health)
        self.assertEqual(code, 1)
        self.assertIn("DOCKER_SOCKET_GID in .env is not its group", line)


class ListTests(unittest.TestCase):
    def test_the_proxy_reaches_the_containers_the_tool_policy_lists(self):
        listed = re.search(r"^targets\[\d+\]: (.+)$", POLICY.read_text(), re.M)[1]
        names = {name for name in listed.split(", ") if ":" not in name}
        self.assertEqual(set(proxy.CONTAINERS), names)


if __name__ == "__main__":
    unittest.main()
