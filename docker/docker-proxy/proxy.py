"""The Docker proxy of the demo stack: the only service that holds the
Docker socket.

The steps of the demo experiments pause, stop and query a few containers.
tumultd runs those steps, and reaches Docker only through this proxy, on a
network of the two alone. The proxy passes the calls those steps make, on
the containers of the demo they may name, and refuses every other call: to
make, change or remove a container, to build or pull an image, and all of
volumes, networks and swarm.

It never passes on what a client sent. It reads the call, checks it against
the lists below, and writes a new one from the values it checked.

What it does not stop: a client may still pause, stop or kill the three
containers, read their settings, and run psql in the two databases, which
can run a command in that container.

    python proxy.py            serve
    python proxy.py --health   0 when Docker answers through the socket
    python proxy.py --status   the health, the calls and the SLO; 0 when
                               Docker answers and the SLO is met

The part joins platform health with these: the check is --health, the SLI is
the share of the calls it let through that Docker answered, and the default
SLO is SLO_PERCENT of them. GET /metrics gives the counts as Prometheus text.
"""

import http.client
import json
import re
import select
import socket
import sys
import threading
import time
from collections import OrderedDict
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import NamedTuple
from urllib.error import HTTPError, URLError
from urllib.parse import parse_qsl, urlsplit
from urllib.request import ProxyHandler, build_opener

SOCKET = "/var/run/docker.sock"
PORT = 2375

# The containers a step may name. The tool policy of the demo
# (docker/policies/demo.toon) lists the same ones under `targets`.
DATABASES = ("demo-postgres", "demo-postgres-standby")
CONTAINERS = ("demo-app", *DATABASES)
# What a step may start in a database container.
PROGRAMS = ("pg_isready", "psql")

SECONDS = r"[0-9]{1,4}"
SIGNAL = r"[A-Za-z0-9]{1,12}"
# The changes a step makes to a container, with the query each may carry.
CHANGES = {
    "kill": {"signal": SIGNAL},
    "pause": {},
    "restart": {"t": SECONDS, "signal": SIGNAL},
    "start": {},
    "stop": {"t": SECONDS, "signal": SIGNAL},
    "unpause": {},
}
# What an exec may not ask for: more rights than the container has, another
# user, or an environment, a folder or an input of the client.
EXEC_NEVER = ("Privileged", "User", "Env", "WorkingDir", "AttachStdin", "Tty")

VERSION = r"(?P<version>/v1\.[0-9]{2})?"
PING = re.compile(VERSION + r"/_ping")
OF_CONTAINER = re.compile(
    VERSION + r"/containers/(?P<name>[A-Za-z0-9_.-]+)/(?P<what>[a-z]+)"
)
OF_EXEC = re.compile(VERSION + r"/exec/(?P<id>[0-9a-f]{64})/(?P<what>[a-z]+)")

# Of the calls the proxy let through, the percent that Docker must answer.
SLO_PERCENT = 99.0

BUSY = "the Docker proxy of the demo has too many calls at one time: try again"

MAX_BODY = 64 * 1024
MAX_HEAD = 64 * 1024
MAX_EXECS = 1000
# A stop waits for the program of the container to end.
ANSWER_S = 330
# An exec that is silent for this long is given up.
SILENT_S = 600
# Docker writes a frame of output in one piece: one that stops half way for
# this long does not go on, and no empty frame may ask for its client.
HALF_S = 5
# How long a client may take to send its request, and to take its answer.
REQUEST_S = 10
TAKE_S = 60
# How often a silent exec asks whether its client is still there.
PROBE_S = 2
# The calls the proxy makes at one time, and the connections it holds. Each
# connection has a thread, and the container has a limit of them: the rest is
# for the health check.
MAX_CALLS = 24
MAX_CONNECTIONS = 48
# A frame of the output of an exec with no byte in it: one byte for stdout,
# three empty ones, and a length of 0.
EMPTY_FRAME = b"\x01" + bytes(7)


class Refused(Exception):
    """A call the proxy does not pass, with its HTTP status."""

    def __init__(self, status: int, reason: str) -> None:
        super().__init__(reason)
        self.status = status


class Left(Exception):
    """The client left before Docker was done."""


class Call(NamedTuple):
    """A call as the proxy writes it for Docker."""

    method: str
    target: str
    body: dict | None = None
    # What the answer means to the proxy: "exec" makes an exec, and "stream"
    # turns the connection into the output of one.
    kind: str = ""


class Execs:
    """The ids of the execs this proxy made: no other one is started."""

    def __init__(self) -> None:
        self._ids: OrderedDict[str, None] = OrderedDict()
        self._lock = threading.Lock()

    def add(self, exec_id: str) -> None:
        with self._lock:
            self._ids[exec_id] = None
            while len(self._ids) > MAX_EXECS:
                self._ids.popitem(last=False)

    def __contains__(self, exec_id: str) -> bool:
        with self._lock:
            return exec_id in self._ids


class Counts:
    """How many calls Docker answered, the proxy refused, Docker failed, and
    the client left before the answer."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._counts = {"answered": 0, "refused": 0, "failed": 0, "left": 0}

    def add(self, outcome: str) -> None:
        with self._lock:
            self._counts[outcome] += 1

    def text(self) -> str:
        """The counts as Prometheus reads them."""
        with self._lock:
            rows = [
                f'docker_proxy_calls_total{{outcome="{outcome}"}} {count}\n'
                for outcome, count in self._counts.items()
            ]
        return "# TYPE docker_proxy_calls_total counter\n" + "".join(rows)


class Frames:
    """Where the output of an exec is: Docker writes it in frames of 8 bytes,
    the last 4 of them a length, and then that many bytes."""

    def __init__(self) -> None:
        self._head = b""
        self._left = 0

    def add(self, chunk: bytes) -> None:
        while chunk:
            if self._left:
                taken = min(self._left, len(chunk))
                self._left -= taken
                chunk = chunk[taken:]
                continue
            need = 8 - len(self._head)
            self._head += chunk[:need]
            chunk = chunk[need:]
            if len(self._head) == 8:
                self._left = int.from_bytes(self._head[4:], "big")
                self._head = b""

    @property
    def whole(self) -> bool:
        """Whether the last frame is complete, so another may follow."""
        return not self._head and not self._left


def checked(method: str, target: str, body: bytes, execs: Execs) -> Call:
    """The call to make for this request, or Refused."""
    parts = urlsplit(target)
    if parts.scheme or parts.netloc or parts.fragment:
        raise Refused(403, "the proxy takes a path only")
    query = parse_qsl(parts.query, keep_blank_values=True)
    if PING.fullmatch(parts.path) and method in ("GET", "HEAD") and not query:
        return Call(method, parts.path)
    if found := OF_CONTAINER.fullmatch(parts.path):
        return _of_container(method, found, query, body)
    if found := OF_EXEC.fullmatch(parts.path):
        return _of_exec(method, found, query, body, execs)
    if method == "GET" and "/containers/" not in parts.path:
        # `docker inspect` of a container that is gone asks for a network,
        # an image and more of that name, and takes only a 404 as "no such".
        raise Refused(404, "no such object: the proxy shows containers only")
    raise Refused(403, f"{method} {parts.path} is not a call of the demo steps")


def _of_container(method: str, found: re.Match, query: list, body: bytes) -> Call:
    name, what = found["name"], found["what"]
    path = f"{found['version'] or ''}/containers/{name}/{what}"
    if name not in CONTAINERS:
        raise Refused(403, f"{name} is not a container of the demo steps")
    if (method, what) == ("GET", "json"):
        _no_query(query)
        return Call(method, path)
    if (method, what) == ("POST", "exec"):
        _no_query(query)
        return Call(method, path, _exec_of(name, _json(body)), "exec")
    if method != "POST" or what not in CHANGES:
        raise Refused(403, f"{method} {what} is not a call of the demo steps")
    if body:
        raise Refused(403, f"{what} takes no body")
    return Call(method, path + _query(query, CHANGES[what]))


def _of_exec(
    method: str, found: re.Match, query: list, body: bytes, execs: Execs
) -> Call:
    path = f"{found['version'] or ''}/exec/{found['id']}/{found['what']}"
    if found["id"] not in execs:
        raise Refused(403, "the proxy did not make this exec")
    _no_query(query)
    if (method, found["what"]) == ("GET", "json"):
        return Call(method, path)
    if (method, found["what"]) != ("POST", "start"):
        raise Refused(403, f"{method} {found['what']} is not a call of the demo steps")
    asked = _json(body)
    if asked.get("Tty") or asked.get("Detach"):
        raise Refused(403, "an exec runs with no terminal, and is waited for")
    return Call(method, path, {"Detach": False, "Tty": False}, "stream")


def _exec_of(name: str, asked: dict) -> dict:
    """The exec to make in `name`: one program of the list and its arguments."""
    if name not in DATABASES:
        raise Refused(403, f"no step runs a program in {name}")
    for key in EXEC_NEVER:
        if asked.get(key):
            raise Refused(403, f"an exec of the demo steps sets no {key}")
    command = asked.get("Cmd")
    if not isinstance(command, list) or not all(isinstance(w, str) for w in command):
        raise Refused(403, "an exec names its command as a list of words")
    if not command or command[0] not in PROGRAMS:
        raise Refused(403, f"an exec starts {' or '.join(PROGRAMS)} only")
    return {"AttachStdout": True, "AttachStderr": True, "Cmd": command}


def _json(body: bytes) -> dict:
    try:
        asked = json.loads(body)
    except ValueError:
        raise Refused(400, "the body is not JSON") from None
    if not isinstance(asked, dict):
        raise Refused(400, "the body is not a JSON object")
    return asked


def _no_query(query: list) -> None:
    _query(query, {})


def _query(query: list, allowed: dict[str, str]) -> str:
    """The query string of `query`, each key once and in its form."""
    names = [name for name, _ in query]
    if len(names) != len(set(names)):
        raise Refused(403, "a setting is there twice")
    for name, value in query:
        if name not in allowed or not re.fullmatch(allowed[name], value):
            raise Refused(403, f"the setting {name} is not one of the demo steps")
    return "?" + "&".join(f"{name}={value}" for name, value in query) if query else ""


class _Docker(http.client.HTTPConnection):
    """A connection to Docker through its socket."""

    def __init__(self, path: str, timeout: float) -> None:
        super().__init__("docker", timeout=timeout)
        self._path = path

    def connect(self) -> None:
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(self.timeout)
        self.sock.connect(self._path)


class Proxy(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address: tuple[str, int], docker: str = SOCKET) -> None:
        super().__init__(address, Handler)
        self.docker = docker
        self.execs = Execs()
        self.counts = Counts()
        self.calls = threading.BoundedSemaphore(MAX_CALLS)
        self.connections = threading.BoundedSemaphore(MAX_CONNECTIONS)

    def process_request(self, request, client_address) -> None:
        """Give the connection a thread, or say at once that there is none."""
        if not self.connections.acquire(blocking=False):
            self._busy(request)
            return
        try:
            super().process_request(request, client_address)
        except RuntimeError:
            self.connections.release()
            self._busy(request)

    def process_request_thread(self, request, client_address) -> None:
        try:
            super().process_request_thread(request, client_address)
        finally:
            self.connections.release()

    def _busy(self, request: socket.socket) -> None:
        body = json.dumps({"message": BUSY}).encode()
        try:
            request.setblocking(False)
            request.send(
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json"
                b"\r\nConnection: close\r\nContent-Length: %d\r\n\r\n" % len(body)
                + body
            )
            # What the client sent is read, or the close would drop the answer.
            request.recv(MAX_BODY)
        except OSError:
            pass
        self.shutdown_request(request)


class Handler(BaseHTTPRequestHandler):
    server: Proxy
    protocol_version = "HTTP/1.1"
    server_version = "docker-proxy"
    sys_version = ""
    timeout = REQUEST_S

    def _serve(self) -> None:
        # One request for each connection.
        self.close_connection = True
        if self.command == "GET" and self.path == "/health":
            problem = docker_problem(self.server.docker)
            self._say(503 if problem else 200, problem or "ok")
            return
        if self.command == "GET" and self.path == "/metrics":
            self._answer(
                200,
                {"Content-Type": "text/plain; version=0.0.4"},
                self.server.counts.text().encode(),
            )
            return
        try:
            call = checked(self.command, self.path, self._body(), self.server.execs)
        except Refused as refused:
            self.server.counts.add("refused")
            self.log_error("refused %.200r: %.200s", self.requestline, str(refused))
            self._say(
                refused.status, f"the Docker proxy of the demo refuses: {refused}"
            )
            return
        if not self.server.calls.acquire(blocking=False):
            self.server.counts.add("refused")
            self.log_error("too many calls: %s", call.target)
            self._say(503, BUSY)
            return
        try:
            self.connection.settimeout(TAKE_S)
            self._pass(call)
        finally:
            self.server.calls.release()

    do_GET = do_HEAD = do_POST = do_PUT = do_DELETE = do_PATCH = do_OPTIONS = _serve

    def _body(self) -> bytes:
        # A page in a browser of this machine sends its origin; a Docker
        # client does not.
        if self.headers.get("Origin"):
            raise Refused(403, "a call from a web page")
        if self.headers.get("Transfer-Encoding"):
            raise Refused(411, "a body needs its length")
        lengths = self.headers.get_all("Content-Length") or ["0"]
        if len(lengths) != 1 or not re.fullmatch(r"[0-9]{1,9}", lengths[0]):
            raise Refused(400, "the length of the body is no number")
        if int(lengths[0]) > MAX_BODY:
            raise Refused(413, "the body is too long")
        return self.rfile.read(int(lengths[0]))

    def _pass(self, call: Call) -> None:
        """Make `call`, give its answer to the client, and count it."""
        try:
            status = self._stream(call) if call.kind == "stream" else self._ask(call)
        except Left:
            self.server.counts.add("left")
            self.log_error("the client left before the end of %s", call.target)
            return
        except (OSError, http.client.HTTPException, ValueError) as error:
            self.server.counts.add("failed")
            self.log_error("Docker did not answer %s: %s", call.target, error)
            self._say(502, f"the Docker proxy of the demo got no answer: {error}")
            return
        if not PING.fullmatch(call.target):
            self.server.counts.add("failed" if status >= 500 else "answered")

    def _ask(self, call: Call) -> int:
        docker = _Docker(self.server.docker, ANSWER_S)
        try:
            docker.request(call.method, call.target, _written(call), _headers(call))
            self._wait_for(docker.sock)
            answer = docker.getresponse()
            body = answer.read()
        finally:
            docker.close()
        if call.kind == "exec" and answer.status == 201:
            self.server.execs.add(str(json.loads(body)["Id"]))
        kept = ("Content-Type", "Api-Version", "Ostype", "Docker-Experimental")
        headers = {name: answer.headers[name] for name in kept if answer.headers[name]}
        self._to_client(self._answer, answer.status, headers, body)
        return answer.status

    def _wait_for(self, docker: socket.socket) -> None:
        """Wait until Docker answers, or the client closes its connection. A
        client that waits for this answer has no reason to close its side."""
        end = time.monotonic() + ANSWER_S
        watched = [docker, self.connection]
        while (left := end - time.monotonic()) > 0:
            ready = select.select(watched, [], [], left)[0]
            if docker in ready:
                return
            if ready and self._closed():
                raise Left
        raise TimeoutError("it took too long")

    def _closed(self) -> bool:
        """Whether the client sends no more. What it did send is dropped."""
        try:
            return not self.connection.recv(MAX_BODY)
        except OSError:
            return True

    def _stream(self, call: Call) -> int:
        """Start an exec and give its output to the client until it ends. The
        client has no input to send: _exec_of attaches none."""
        docker = _Docker(self.server.docker, SILENT_S)
        try:
            docker.connect()
            body = _written(call) or b""
            docker.sock.sendall(
                f"POST {call.target} HTTP/1.1\r\nHost: docker\r\n"
                "Content-Type: application/json\r\n"
                "Connection: Upgrade\r\nUpgrade: tcp\r\n"
                f"Content-Length: {len(body)}\r\n\r\n".encode() + body
            )
            head, rest = _head(docker.sock)
            status = int(head.split(b" ", 2)[1])
            if status not in (101, 200):
                self._to_client(self._say, status, _rest(docker.sock, head, rest))
                return status
            self._copy(docker.sock, head, rest)
            return status
        finally:
            docker.close()

    def _copy(self, docker: socket.socket, head: bytes, rest: bytes) -> None:
        """Give the output of an exec to the client until it ends or the
        client leaves. The Docker CLI has no input to send and closes its side
        at once, so that does not say that it left. A write does: while the
        exec is silent, an empty frame asks for an answer."""
        frames = Frames()
        frames.add(rest)
        watched = [docker, self.connection]
        silent = time.monotonic()
        try:
            self.wfile.write(head + rest)
            while True:
                ready = select.select(watched, [], [], PROBE_S)[0]
                if self.connection in ready and self._closed():
                    watched.remove(self.connection)
                if docker in ready:
                    chunk = docker.recv(MAX_BODY)
                    if not chunk:
                        return
                    frames.add(chunk)
                    self.wfile.write(chunk)
                    silent = time.monotonic()
                elif time.monotonic() - silent > (SILENT_S if frames.whole else HALF_S):
                    raise TimeoutError("the exec was silent for too long")
                elif frames.whole:
                    self.wfile.write(EMPTY_FRAME)
        except (BrokenPipeError, ConnectionResetError):
            raise Left from None

    def _to_client(self, give, *args) -> None:
        """Give an answer to the client. A step that was stopped is gone by
        then: Docker did answer, so that is no failure of Docker."""
        try:
            give(*args)
        except (BrokenPipeError, ConnectionResetError):
            self.log_error("the client left before the answer")

    def _say(self, status: int, message: str) -> None:
        body = json.dumps({"message": message}).encode()
        self._answer(status, {"Content-Type": "application/json"}, body)

    def _answer(self, status: int, headers: dict[str, str], body: bytes) -> None:
        self.send_response(status)
        for name, value in headers.items():
            self.send_header(name, value)
        if status not in (204, 304):
            self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def log_request(self, code="-", size="-") -> None:
        """Only what is refused or fails is logged."""


def _written(call: Call) -> bytes | None:
    return None if call.body is None else json.dumps(call.body).encode()


def _headers(call: Call) -> dict[str, str]:
    return {} if call.body is None else {"Content-Type": "application/json"}


def _head(docker: socket.socket) -> tuple[bytes, bytes]:
    """The head of an answer, with its empty line, and what came after it."""
    got = b""
    while b"\r\n\r\n" not in got:
        chunk = docker.recv(4096)
        if not chunk or len(got) > MAX_HEAD:
            raise ValueError("Docker sent no whole answer")
        got += chunk
    head, _, rest = got.partition(b"\r\n\r\n")
    return head + b"\r\n\r\n", rest


def _rest(docker: socket.socket, head: bytes, rest: bytes) -> str:
    """The message of an exec that Docker did not start."""
    length = re.search(rb"(?i)\r\ncontent-length: *([0-9]{1,6})\r\n", head)
    while length and len(rest) < int(length[1]):
        chunk = docker.recv(4096)
        if not chunk:
            break
        rest += chunk
    try:
        return str(json.loads(rest)["message"])
    except (ValueError, KeyError, TypeError):
        return "Docker did not start the exec"


def docker_problem(path: str) -> str | None:
    """Why Docker does not answer through the socket, or None when it does."""
    docker = _Docker(path, 3)
    try:
        docker.request("GET", "/_ping")
        status = docker.getresponse().status
    except PermissionError:
        return (
            "the proxy may not open the Docker socket: DOCKER_SOCKET_GID in .env "
            "is not its group. Run make demo again"
        )
    except (OSError, http.client.HTTPException) as error:
        return f"Docker does not answer: {error}"
    finally:
        docker.close()
    return None if status == 200 else f"Docker answered HTTP {status}"


def fetched(url: str) -> tuple[int, str]:
    """The status and the body of a page of the proxy that runs."""
    try:
        with build_opener(ProxyHandler({})).open(url, timeout=5) as answer:
            return answer.status, answer.read().decode()
    except HTTPError as error:
        return error.code, error.read().decode()
    except URLError as error:
        return 0, json.dumps({"message": f"the proxy does not answer: {error.reason}"})


def health(base: str) -> int:
    status, body = fetched(f"{base}/health")
    print(json.loads(body)["message"])
    return 0 if status == 200 else 1


def status(base: str) -> int:
    """Print the row of this part of the platform."""
    up, said = fetched(f"{base}/health")
    rows = re.findall(r'\{outcome="(\w+)"\} (\d+)', fetched(f"{base}/metrics")[1])
    counts = {outcome: int(count) for outcome, count in rows}
    answered, failed = counts.get("answered", 0), counts.get("failed", 0)
    passed = answered + failed
    share = 100.0 * answered / passed if passed else 100.0
    met = share >= SLO_PERCENT
    print(
        f"docker-proxy: {'up' if up == 200 else 'down: ' + json.loads(said)['message']}; "
        f"{answered} of {passed} calls answered ({share:.1f} %, SLO {SLO_PERCENT:g} %, "
        f"{'met' if met else 'missed'}); {counts.get('refused', 0)} refused"
    )
    return 0 if up == 200 and met else 1


USAGE = "usage: proxy.py [--health|--status]"


def main(args: list[str]) -> int:
    base = f"http://127.0.0.1:{PORT}"
    if args == ["--health"]:
        return health(base)
    if args == ["--status"]:
        return status(base)
    if args:
        print(USAGE, file=sys.stderr)
        return 2
    # Every address of the container: its one network is that of tumultd.
    Proxy(("0.0.0.0", PORT)).serve_forever()  # nosec B104
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
