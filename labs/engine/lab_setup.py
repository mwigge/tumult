"""Make the users of the learn labs in Krönika, and the token the labs send runs with.

The service lab-setup of docker/docker-compose.labs.yml runs this once
tumultd is healthy. With the bootstrap token of admin it makes four users:

    lab-runner  operator, every environment: the token of the labs. The
                daemon takes a journal only from a token with no
                environment scope, and each lab run names the environment lab.
    learner     operator, environment lab: the learner signs in to Krönika
                with it and sees the lab runs only.
    reviewer    approver, environment lab: verifies a record the learner
                submits, since the one who enters a record cannot verify it.
    second-admin
                admin, every environment: the other person of the example for
                production, where admin may not approve a run that admin
                asked for. No token of it is made.

It mints a token for lab-runner and writes it to the token volume, which
only the labs read. It mints one for learner too: the drill of the DR lab
enters the record of the drill as learner, so the record names the one
who did it, and the token can do no more than learner can. The labs get
no token of reviewer: reviewer verifies the record in Krönika, so the
sign-off stays with another user. A token the daemon still knows is kept,
so a second start changes nothing. The labs never get the bootstrap token.

The Tour and make demo-check call tumult-mcp as the user demo-tour, an
operator of every environment: the least role tumult-mcp starts a run for.
Setup makes a token for MCP of that user and writes it to the token volume.
Such a token opens tumult-mcp and no route of the API but the few MCP needs.
It lives MCP_TOKEN_DAYS days. A start keeps it while it is good for
MCP_TOKEN_RENEW_DAYS days more. Else the start revokes what setup made
before and makes a new one, so the user has one live token of setup.

A user that is there keeps its password, and gets its role and environments
again. learner, reviewer and second-admin are people: a new one signs in
with DEMO_PASSWORD, as admin does. lab-runner and demo-tour are services: each
has a token, and a random password that nobody needs.

The lab targets send no telemetry, and an SLO counts only the complete UTC
days of its window. So for each lab SLO that Krönika does not hold yet,
setup first sends 14 days of made-up traffic to the OTLP/HTTP route of
tumultd, with the ingest token: one event every five minutes, as the entry
spans of the service and operation the SLO reads, in the environment lab,
with one bad day 3 days ago. With it, the SLO of the checkout reads care
and the other two read room. Setup saves each SLO as soon as its traffic
went in, so an SLO Krönika holds already gets no second copy, also after
a setup that stopped part way, and a Krönika reset to nothing gets the
traffic again.
`--write-traffic` writes those requests to files instead, for the API test
that counts them as the daemon does.

Then it saves the SLO of each lab target in Krönika as a draft: the one SLO
file of the shop, of the orders app and of the teaching API, which compose
mounts in LAB_SLO_DIR. Each names the environment lab and a function of
Tumult Learning Lab, so Krönika lists it for the lab, never for Demo Firm.
Setup refuses a file of another environment. An SLO Krönika holds already
is kept. The image of setup has no YAML library, so `slo_document` reads
the plain YAML of these files, and refuses anything else with its line.

A draft counts for no DORA row, so reviewer activates each draft: admin
saved it, and the one who saves a draft may not activate it. Setup mints a
token of reviewer that ends in ACTIVATION_TOKEN_S seconds, activates with
it, and revokes it. The token is never written, so the labs still get no
token of reviewer. An SLO that is active already is kept, and no token is
minted, so a second start changes nothing.

It registers one experiment of the demo too, as a user does in their own
Tumult: demo-postgres.toon. So an alert on that database leads to a suggested
test from the first minute. Krönika keeps one copy of the same file.

Settings: KRONIKA_URL (the daemon), KRONIKA_ADMIN_TOKEN (its bootstrap
token), KRONIKA_INGEST_TOKEN (the token of its OTLP routes), LAB_TOKEN_DIR
(the token volume), DEMO_PASSWORD (the password of each person it makes),
DEMO_EXPERIMENT_FILE (the experiment it registers) and LAB_SLO_DIR (the SLO
files of the labs).

    python lab_setup.py
    python lab_setup.py --write-traffic SLO_DIR OUT_DIR NOW_S
"""

import json
import os
import re
import sys
import time
from collections.abc import Iterator, Sequence
from pathlib import Path
from typing import NamedTuple
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener

TOKEN_NAME = "lab-runner.token"
TOKEN_USER = "lab-runner"
# The token the DR lab enters the record of a drill with.
LEARNER_TOKEN_NAME = "learner.token"
LEARNER = "learner"
TOKEN_PREFIX = "kro_"
# The admin who approves a T3 run that the user admin asked for.
SECOND_ADMIN = "second-admin"
# The approver who activates the SLOs of the labs, the name of the token
# setup mints for it, and how long that token lives.
REVIEWER = "reviewer"
ACTIVATION_TOKEN_NAME = "lab-setup activates the lab SLOs"
ACTIVATION_TOKEN_S = 300
# The token for MCP of the Tour and make demo-check, and its name in Krönika.
TOUR_TOKEN_NAME = "demo-tour.token"
TOUR_TOKEN_TITLE = "lab-setup: the tour and make demo-check"
TOKEN_FOR_MCP = "mcp"
# tumultd gives a token for MCP 90 days at most, by its own clock.
MCP_TOKEN_DAYS = 89
MCP_TOKEN_RENEW_DAYS = 30
DAY_NS = 86_400 * 1_000_000_000
LAB_ENVIRONMENT = "lab"
# The labs run as 10001; the token is theirs, the folder stays root's.
# The labs read a token as its owner, and lab-setup, which runs as root
# with no DAC capability, reads it back at the next start as its group.
LAB_OWNER = (10001, 0)
DIRECTORY_OWNER = (0, 10001)
TIMEOUT_S = 10


class LabUser(NamedTuple):
    """A user of the labs in Krönika: a person who signs in with the password
    of the demo, or a service with a token."""

    name: str
    role: str
    environments: list[str]
    person: bool


USERS = (
    LabUser(TOKEN_USER, "operator", [], person=False),
    LabUser(LEARNER, "operator", ["lab"], person=True),
    LabUser(REVIEWER, "approver", ["lab"], person=True),
    LabUser(SECOND_ADMIN, "admin", [], person=True),
)
TOUR_USER = LabUser("demo-tour", "operator", [], person=False)


class _NoRedirect(HTTPRedirectHandler):
    """Answer a redirect as it is: the admin token goes to the daemon only."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


OPENER = build_opener(ProxyHandler({}), _NoRedirect())


USAGE = "usage: lab_setup.py [--write-traffic SLO_DIR OUT_DIR NOW_S]"


def main(args: Sequence[str] = ()) -> None:
    if args:
        if len(args) != 4 or args[0] != "--write-traffic":
            print(USAGE, file=sys.stderr)
            raise SystemExit(2)
        write_traffic(Path(args[1]), Path(args[2]), int(args[3]))
        return
    password = os.environ["DEMO_PASSWORD"]
    url = os.environ["KRONIKA_URL"].rstrip("/")
    admin_token = os.environ["KRONIKA_ADMIN_TOKEN"]
    ingest_token = os.environ.get("KRONIKA_INGEST_TOKEN", "")
    slo_dir = os.environ.get("LAB_SLO_DIR", "")
    token_dir = Path(os.environ["LAB_TOKEN_DIR"])
    try:
        said = provide(
            url,
            admin_token,
            token_dir,
            password,
            owner=LAB_OWNER,
            dir_owner=DIRECTORY_OWNER,
        )
        said += tour_token(url, admin_token, token_dir, owner=LAB_OWNER)
        experiment = os.environ.get("DEMO_EXPERIMENT_FILE", "")
        said.append(
            register_experiment(url, admin_token, Path(experiment))
            if experiment
            else "registered no experiment: DEMO_EXPERIMENT_FILE names no file"
        )
        folder = Path(slo_dir)
        said += (
            send_traffic(url, admin_token, ingest_token, folder, int(time.time()))
            + save_slos(url, admin_token, folder)
            + activate_slos(url, admin_token, folder)
            if slo_dir
            else ["saved no SLO: LAB_SLO_DIR names no folder"]
        )
    except RuntimeError as exc:
        print(f"lab-setup: {exc}", file=sys.stderr)
        raise SystemExit(1) from None
    for line in said:
        print(f"lab-setup: {line}")


def provide(
    url: str,
    admin_token: str,
    directory: Path,
    password: str,
    *,
    owner: tuple[int, int],
    dir_owner: tuple[int, int],
) -> list[str]:
    """Make the users and the token of the labs; what was done, line by line."""
    os.chown(directory, *dir_owner)
    # The labs read the folder as group 10001, and only they do.
    os.chmod(directory, 0o750)  # nosec B103
    client = _Client(url, admin_token)
    listed = client.users()
    said: list[str] = []
    ids = {user.name: _user(client, user, password, listed, said) for user in USERS}
    said.append(
        _token(client, directory / TOKEN_NAME, USERS[0], ids[TOKEN_USER], owner)
    )
    said.append(
        _token(client, directory / LEARNER_TOKEN_NAME, USERS[1], ids[LEARNER], owner)
    )
    return said


def tour_token(
    url: str, admin_token: str, directory: Path, *, owner: tuple[int, int]
) -> list[str]:
    """Make the user of the Tour and its token for MCP, or keep the token
    while it is good for a while; what was done, line by line."""
    client = _Client(url, admin_token)
    said: list[str] = []
    user_id = _user(client, TOUR_USER, "", client.users(), said)
    path = directory / TOUR_TOKEN_NAME
    now_ns = time.time_ns()
    live = client.live_mcp_tokens(user_id, now_ns)
    renew_at = now_ns + MCP_TOKEN_RENEW_DAYS * DAY_NS
    lasts = len(live) == 1 and live[0]["expires_at_ns"] > renew_at
    if lasts and path.is_file() and client.names(_read_token(path), TOUR_USER):
        return [*said, f"kept the token for MCP of {TOUR_USER.name}"]
    # First the old ones: a user holds 20 live tokens for MCP at most, and a
    # start that stops before it writes the file would leave one more.
    for row in live:
        client.revoke(row["id"], TOUR_USER.name)
    _publish(path, client.mcp_token(user_id, now_ns + MCP_TOKEN_DAYS * DAY_NS), owner)
    return [
        *said,
        f"made the token for MCP of {TOUR_USER.name}, for the tour and make demo-check",
    ]


def _where(user: LabUser) -> str:
    if not user.environments:
        return "every environment"
    return "environment " + ", ".join(user.environments)


def _user(
    client: "_Client",
    user: LabUser,
    password: str,
    listed: dict[str, str],
    said: list[str],
) -> str:
    """The id of `user`, made when it is not there; its role and scopes set."""
    if user.name not in listed:
        made = client.make_user(user, password)
        if made is not None:
            said.append(f"made the user {user.name} ({user.role}, {_where(user)})")
            return made
        listed.update(client.users())
        if user.name not in listed:
            raise RuntimeError(
                f"Krönika says {user.name} exists, but does not list the user "
                f"{user.name}"
            )
    user_id = listed[user.name]
    client.call(
        f"/api/users/{quote(user_id)}/role",
        {"role": user.role},
        "set the role of " + user.name,
    )
    client.call(
        f"/api/users/{quote(user_id)}/scopes",
        {"environments": user.environments},
        "set the environments of " + user.name,
    )
    said.append(f"set the role and environments of {user.name}")
    return user_id


def _token(
    client: "_Client",
    path: Path,
    user: LabUser,
    user_id: str,
    owner: tuple[int, int],
) -> str:
    """Keep the token of `user` the daemon knows, or write a new one."""
    if path.is_file() and client.knows(_read_token(path), user):
        return f"kept the token of {user.name}"
    status, answer = client.request(
        "/api/tokens", {"name": user.name, "user_id": user_id}
    )
    token = answer.get("token")
    if (
        status != 201
        or not isinstance(token, str)
        or not token.startswith(TOKEN_PREFIX)
    ):
        raise RuntimeError(_refusal(f"mint the token of {user.name}", status, answer))
    _publish(path, token, owner)
    if user.name == LEARNER:
        return f"made the token of {LEARNER} for the drill of the DR lab"
    return f"made the token of {user.name} for the labs"


def _read_token(path: Path) -> str:
    """The token in `path`, or "" when setup may not read it.

    A token of a start before 3.1.1 was for user 10001 alone; setup writes
    a new one in its place.
    """
    try:
        return path.read_text(encoding="utf-8").strip()
    except PermissionError:
        return ""


def _refusal(step: str, status: int, answer: dict) -> str:
    reason = answer.get("error") or "no reason given"
    return f"Krönika refused to {step}: HTTP {status}: {reason}"


# The plain YAML of the SLO files of the labs: `key: value`, `key:` with a
# block under it, list items of keys and values, and flow lists of words.
KEY_VALUE = re.compile(r"^([a-z_]+):(?: (.+))?$")
WORD = re.compile(r"^[A-Za-z0-9 ._/-]+$")
WHOLE = re.compile(r"^-?[0-9]+$")
DECIMAL = re.compile(r"^-?[0-9]+\.[0-9]+$")


class _Line(NamedTuple):
    number: int
    indent: int
    text: str


def _scalar(text: str, number: int) -> object:
    """A value of a line: a whole number, a decimal, a word or a flow list."""
    if text.startswith("[") and text.endswith("]"):
        inner = text[1:-1].strip()
        return (
            [_scalar(item.strip(), number) for item in inner.split(",")]
            if inner
            else []
        )
    if not WORD.fullmatch(text):
        raise ValueError(f"line {number}: a value the SLO files of the labs do not use")
    if WHOLE.fullmatch(text):
        return int(text)
    if DECIMAL.fullmatch(text):
        return float(text)
    return text


def _lines(text: str) -> list[_Line]:
    """The lines that hold something, with their indent; no comment."""
    found = []
    for number, raw in enumerate(text.splitlines(), start=1):
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        if "\t" in raw:
            raise ValueError(f"line {number}: indent with spaces")
        found.append(_Line(number, len(raw) - len(raw.lstrip(" ")), raw.strip()))
    return found


def _block(lines: list[_Line], at: int, indent: int) -> tuple[object, int]:
    """The map or list that starts at line `at` with `indent`; the value and
    the place of the line after it."""
    if lines[at].text.startswith("- "):
        return _items(lines, at, indent)
    return _map(lines, at, indent)


def _items(lines: list[_Line], at: int, indent: int) -> tuple[list, int]:
    items = []
    while at < len(lines) and lines[at].indent == indent:
        line = lines[at]
        if not line.text.startswith("- ") or not KEY_VALUE.match(line.text[2:]):
            raise ValueError(
                f"line {line.number}: a list item that is no key and value"
            )
        lines[at] = _Line(line.number, indent + 2, line.text[2:])
        item, at = _map(lines, at, indent + 2)
        items.append(item)
    return items, at


def _map(lines: list[_Line], at: int, indent: int) -> tuple[dict, int]:
    found: dict[str, object] = {}
    while at < len(lines) and lines[at].indent == indent:
        line = lines[at]
        pair = KEY_VALUE.match(line.text)
        if pair is None:
            what = (
                "a list item that is no key and value"
                if line.text.startswith("-")
                else "no key and value"
            )
            raise ValueError(f"line {line.number}: {what}")
        key, value = pair[1], pair[2]
        if key in found:
            raise ValueError(f"line {line.number}: the key {key} twice")
        if value is not None:
            found[key] = _scalar(value.strip(), line.number)
            at += 1
            continue
        if at + 1 >= len(lines) or lines[at + 1].indent <= indent:
            raise ValueError(f"line {line.number}: the key {key} has no value")
        found[key], at = _block(lines, at + 1, lines[at + 1].indent)
    if at < len(lines) and lines[at].indent > indent:
        raise ValueError(
            f"line {lines[at].number}: an indent the line before does not open"
        )
    return found, at


def slo_document(text: str) -> dict[str, object]:
    """The SLO file `text` as YAML reads it, for the plain YAML of the SLO
    files of the labs. A ValueError names the first line it cannot read."""
    lines = _lines(text)
    if not lines:
        raise ValueError("the file holds no SLO")
    document, at = _map(lines, 0, lines[0].indent)
    if at < len(lines):
        raise ValueError(
            f"line {lines[at].number}: an indent the line before does not open"
        )
    return document


def lab_slos(folder: Path) -> list[dict[str, object]]:
    """Each SLO file of `folder`, in the order of the file names. A
    RuntimeError names a file setup cannot read, or one of an environment
    other than lab."""
    found = []
    for path in sorted(folder.glob("*.slo.yaml")):
        try:
            slo = slo_document(path.read_text(encoding="utf-8"))
        except (OSError, UnicodeError, ValueError) as error:
            raise RuntimeError(
                f"cannot read the SLO file {path.name}: {error}"
            ) from error
        if slo.get("environment") != LAB_ENVIRONMENT:
            raise RuntimeError(
                f"cannot read the SLO file {path.name}: it names the environment "
                f"{slo.get('environment')}, and a lab SLO is of the environment "
                f"{LAB_ENVIRONMENT}"
            )
        found.append(slo)
    return found


# The made-up traffic of the lab SLOs: 14 days before the day setup runs,
# one event every five minutes. Every event works, but on the bad day, 3
# days ago.
TRAFFIC_DAYS = 14
BAD_DAY = 3
EVENTS_A_DAY = 288
DAY_S = 86400

# How many events fail on the bad day, by SLO id. 12 failed checkouts of
# 4032 leave about 40 % of the budget of 99.5 %, so the checkout reads
# care. 6 failed events leave about 85 % of the budget of 99 %, so the
# orders app and the teaching API read room.
TRAFFIC = {
    "lab-checkout-availability": 12,
    "lab-orders-availability": 6,
    "lab-teaching-api-availability": 6,
}

# The protobuf of OTLP: a span of kind server, and the status code error.
SPAN_KIND_SERVER = 2
STATUS_CODE_ERROR = 2


def _varint(value: int) -> bytes:
    out = bytearray()
    while value > 0x7F:
        out.append(value & 0x7F | 0x80)
        value >>= 7
    out.append(value)
    return bytes(out)


def _field(number: int, payload: bytes) -> bytes:
    """A field that holds bytes, a text or a message."""
    return _varint(number << 3 | 2) + _varint(len(payload)) + payload


def _number(number: int, value: int) -> bytes:
    """A field that holds a whole number or an enum."""
    return _varint(number << 3) + _varint(value)


def _time(number: int, ns: int) -> bytes:
    """A field that holds a time in nanoseconds, as 8 bytes."""
    return _varint(number << 3 | 1) + ns.to_bytes(8, "little")


def _attribute(key: str, value: str | int) -> bytes:
    """A KeyValue: a text, or a whole number."""
    held = _field(1, value.encode()) if isinstance(value, str) else _number(3, value)
    return _field(1, key.encode()) + _field(2, held)


def _operation(slo: dict[str, object]) -> str:
    """The name of the made-up spans of `slo`: the first operation its SLI
    reads. An SLI that names none reads every entry span of the service."""
    sli = slo.get("sli")
    operations = sli.get("operations") if isinstance(sli, dict) else None
    if isinstance(operations, list) and operations:
        return str(operations[0])
    return str(slo.get("service"))


def day_request(
    slo: dict[str, object], number: int, ago: int, now_s: int, on_the_bad_day: int
) -> bytes:
    """The OTLP trace request of the made-up traffic of `slo`, the lab SLO
    at place `number` of its folder, on the UTC day `ago` days before
    `now_s`: one root span of kind server every five minutes, named as the
    operation the SLO reads, of its service in its environment. On the bad
    day, `on_the_bad_day` of them fail: HTTP 500 with the status error. The
    others answer 200."""
    failed = on_the_bad_day if ago == BAD_DAY else 0
    name = _operation(slo).encode()
    first_ns = (now_s // DAY_S - ago) * DAY_S * 10**9
    step_ns = DAY_S // EVENTS_A_DAY * 10**9
    spans = []
    for event in range(EVENTS_A_DAY):
        # The failed events are spread over the day, `failed` of them.
        fails = (event + 1) * failed // EVENTS_A_DAY > event * failed // EVENTS_A_DAY
        start_ns = first_ns + event * step_ns
        took_ns = (40 + event * 37 % 200) * 10**6
        ids = bytes([number, ago])
        span = (
            _field(1, b"tumult-lab" + ids + event.to_bytes(4, "big"))
            + _field(2, b"lab" + ids + event.to_bytes(3, "big"))
            + _field(5, name)
            + _number(6, SPAN_KIND_SERVER)
            + _time(7, start_ns)
            + _time(8, start_ns + took_ns)
            + _field(9, _attribute("http.response.status_code", 500 if fails else 200))
        )
        if fails:
            span += _field(15, _number(3, STATUS_CODE_ERROR))
        spans.append(_field(2, span))
    resource = _field(1, _attribute("service.name", str(slo.get("service"))))
    resource += _field(
        1, _attribute("deployment.environment.name", str(slo.get("environment")))
    )
    return _field(1, _field(1, resource) + _field(2, b"".join(spans)))


def _traffic_of(
    folder: Path,
) -> Iterator[tuple[int, dict[str, object], int | None]]:
    """Each lab SLO of `folder` with its place, and the failed events of
    the bad day of its made-up traffic, or None when setup makes up none
    for it."""
    for number, slo in enumerate(lab_slos(folder)):
        yield number, slo, TRAFFIC.get(str(slo.get("id")))


def _no_traffic(slo_id: str) -> str:
    known = sorted(TRAFFIC)
    return (
        f"sent no made-up traffic for the SLO {slo_id}: setup makes up traffic "
        f"for the SLOs {', '.join(known[:-1])} and {known[-1]} only"
    )


def send_traffic(
    url: str, admin_token: str, ingest_token: str, folder: Path, now_s: int
) -> list[str]:
    """Send the made-up traffic of each SLO of `folder` that Krönika does
    not hold yet to its OTLP/HTTP route, with `ingest_token`; what was
    done, line by line, in the order of the file names.

    Each SLO is saved as soon as its traffic went in, so a setup that
    stops part way never sends that traffic twice: the next start finds
    the SLO and sends none for it."""
    if not ingest_token:
        return [
            "sent no made-up traffic: KRONIKA_INGEST_TOKEN is empty, so the window "
            "of each lab SLO holds no event"
        ]
    client = _Client(url, admin_token)
    said = []
    for number, slo, traffic in _traffic_of(folder):
        slo_id = str(slo.get("id"))
        if client.holds_slo(slo_id):
            said.append(
                f"sent no made-up traffic for the SLO {slo_id}: Krönika holds the "
                "SLO already"
            )
            continue
        if traffic is None:
            said.append(_no_traffic(slo_id))
            continue
        for ago in range(TRAFFIC_DAYS, 0, -1):
            client.send_traces(
                day_request(slo, number, ago, now_s, traffic),
                ingest_token,
                f"take the made-up traffic of the SLO {slo_id}",
            )
        said.append(
            f"sent {TRAFFIC_DAYS} days of made-up traffic of {slo.get('service')} "
            f"for the SLO {slo_id}, with one bad day {BAD_DAY} days ago"
        )
        said.append(_save_slo(client, slo))
    return said


def write_traffic(folder: Path, out: Path, now_s: int) -> None:
    """Write the requests `send_traffic` sends for the SLOs of `folder` at
    `now_s` to `out`, one file for each SLO and day:
    `<SLO id>.<days ago>-days-ago.pb`."""
    out.mkdir(parents=True, exist_ok=True)
    for number, slo, traffic in _traffic_of(folder):
        if traffic is None:
            continue
        for ago in range(TRAFFIC_DAYS, 0, -1):
            path = out / f"{slo.get('id')}.{ago:02d}-days-ago.pb"
            path.write_bytes(day_request(slo, number, ago, now_s, traffic))


def register_experiment(url: str, admin_token: str, path: Path) -> str:
    """Register the experiment in `path` in Krönika, which checks it first; what
    was done."""
    step = f"register the experiment {path.name}"
    client = _Client(url, admin_token)
    try:
        toon = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise RuntimeError(f"cannot {step}: {exc.strerror}") from exc
    status, answer = client.request("/api/runs/validate", {"toon": toon})
    if status != 200 or answer.get("valid") is not True:
        raise RuntimeError(_refusal(step, status, answer))
    done = "registered" if answer.get("registered") else "kept"
    return f"{done} the experiment {path.name}"


def save_slos(url: str, admin_token: str, folder: Path) -> list[str]:
    """Save each SLO file of `folder` in Krönika as a draft; what was done,
    line by line, in the order of the file names."""
    client = _Client(url, admin_token)
    return [_save_slo(client, slo) for slo in lab_slos(folder)]


def _save_slo(client: "_Client", slo: dict[str, object]) -> str:
    """Save `slo` in Krönika as a draft, or keep the one it holds; what
    was done."""
    status, answer = client.request("/api/slos", slo)
    if status not in {200, 201}:
        raise RuntimeError(_refusal(f"save the SLO {slo.get('id')}", status, answer))
    if status == 201:
        return (
            f"saved the SLO {slo.get('id')} as a draft in environment "
            f"{slo.get('environment')}"
        )
    return f"kept the SLO {slo.get('id')}"


def activate_slos(url: str, admin_token: str, folder: Path) -> list[str]:
    """Have reviewer activate each SLO of `folder` that Krönika holds as a
    draft; what was done, line by line, in the order of the file names."""
    client = _Client(url, admin_token)
    ids = [str(slo.get("id")) for slo in lab_slos(folder)]
    drafts = [slo_id for slo_id in ids if client.slo_status(slo_id) != "active"]
    kept = [f"kept the active SLO {slo_id}" for slo_id in ids if slo_id not in drafts]
    if not drafts:
        return kept
    reviewer = client.users().get(REVIEWER)
    if reviewer is None:
        return kept + [
            f"did not activate the SLOs {', '.join(drafts)}: there is no user "
            f"{REVIEWER}"
        ]
    token_id, token = client.short_token(reviewer, ACTIVATION_TOKEN_S)
    try:
        for slo_id in drafts:
            client.activate(slo_id, token)
    finally:
        client.revoke(token_id, REVIEWER)
    return [
        (
            f"{REVIEWER} activated the SLO {slo_id} in environment {LAB_ENVIRONMENT}"
            if slo_id in drafts
            else f"kept the active SLO {slo_id}"
        )
        for slo_id in ids
    ]


class _Client:
    """The calls setup makes to the daemon, each with the admin token."""

    def __init__(self, url: str, admin_token: str) -> None:
        self.url = url
        self.admin_token = admin_token

    def users(self) -> dict[str, str]:
        """The id of each user, by name."""
        status, answer = self.request("/api/users")
        users = answer.get("users")
        if status != 200 or not isinstance(users, list):
            raise RuntimeError(_refusal("list the users", status, answer))
        return {
            str(u.get("username")): str(u.get("id"))
            for u in users
            if isinstance(u, dict)
        }

    def make_user(self, user: LabUser, password: str) -> str | None:
        """The id of the new user; None when the daemon says it exists."""
        payload: dict = {
            "username": user.name,
            "role": user.role,
            "env_scopes": user.environments,
        }
        if user.person:
            payload["password"] = password
        status, answer = self.request("/api/users", payload)
        if status == 409:
            return None
        user_id = answer.get("id")
        if status != 201 or not isinstance(user_id, str):
            raise RuntimeError(_refusal(f"make the user {user.name}", status, answer))
        return user_id

    def slo_status(self, slo_id: str) -> str:
        """The status of the newest version of the SLO `slo_id`, which the
        daemon gives under `slo`."""
        status, answer = self.request(f"/api/slos/{quote(slo_id)}")
        newest = answer.get("slo")
        found = newest.get("status") if isinstance(newest, dict) else None
        if status != 200 or not isinstance(found, str):
            raise RuntimeError(_refusal(f"read the SLO {slo_id}", status, answer))
        return found

    def holds_slo(self, slo_id: str) -> bool:
        """Whether Krönika holds an SLO of the id `slo_id`."""
        status, answer = self.request(f"/api/slos/{quote(slo_id)}")
        if status == 404:
            return False
        if status != 200:
            raise RuntimeError(_refusal(f"read the SLO {slo_id}", status, answer))
        return True

    def send_traces(self, body: bytes, token: str, step: str) -> None:
        """POST the OTLP trace request `body` to the OTLP/HTTP route of the
        daemon with `token`; `step` names it when the daemon refuses."""
        request = Request(
            self.url + "/v1/traces",
            data=body,
            headers={"Content-Type": "application/x-protobuf"},
            method="POST",
        )
        request.add_unredirected_header("Authorization", "Bearer " + token)
        status, answer = self._open(request)
        if status != 200:
            raise RuntimeError(_refusal(step, status, answer))

    def short_token(self, user_id: str, seconds: int) -> tuple[str, str]:
        """The id and the text of a new token of the user `user_id` that
        ends in `seconds`."""
        status, answer = self.request(
            "/api/tokens",
            {
                "name": ACTIVATION_TOKEN_NAME,
                "user_id": user_id,
                "expires_at_ns": time.time_ns() + seconds * 1_000_000_000,
            },
        )
        token, token_id = answer.get("token"), answer.get("id")
        if (
            status != 201
            or not isinstance(token, str)
            or not token.startswith(TOKEN_PREFIX)
            or not isinstance(token_id, str)
        ):
            raise RuntimeError(
                _refusal(f"mint the token of {REVIEWER}", status, answer)
            )
        return token_id, token

    def activate(self, slo_id: str, token: str) -> None:
        """Activate the SLO `slo_id` as the owner of `token`."""
        status, answer = self.request(
            f"/api/slos/{quote(slo_id)}/activate", {}, token=token
        )
        step = f"activate the SLO {slo_id} as {REVIEWER}"
        if status != 200:
            raise RuntimeError(_refusal(step, status, answer))
        if answer.get("status") != "active":
            said = {"error": f"it says {answer.get('status')}, not active"}
            raise RuntimeError(_refusal(step, status, said))

    def revoke(self, token_id: str, name: str) -> None:
        """Revoke the token with the id `token_id`, of the user `name`."""
        self.call(
            f"/api/tokens/{quote(token_id)}/revoke",
            {},
            f"revoke the token of {name}",
        )

    def live_mcp_tokens(self, user_id: str, now_ns: int) -> list[dict]:
        """The tokens for MCP setup made for the user `user_id` that still
        open tumult-mcp at `now_ns`."""
        status, answer = self.request("/api/tokens")
        rows = answer.get("tokens")
        if status != 200 or not isinstance(rows, list):
            raise RuntimeError(_refusal("list the tokens", status, answer))
        return [
            row
            for row in rows
            if row["user_id"] == user_id
            and row["name"] == TOUR_TOKEN_TITLE
            and row["kind"] == TOKEN_FOR_MCP
            and not row["revoked"]
            and row["expires_at_ns"] > now_ns
        ]

    def mcp_token(self, user_id: str, expires_at_ns: int) -> str:
        """A new token for MCP of the user of the Tour."""
        status, answer = self.request(
            "/api/tokens",
            {
                "name": TOUR_TOKEN_TITLE,
                "user_id": user_id,
                "kind": TOKEN_FOR_MCP,
                "expires_at_ns": expires_at_ns,
            },
        )
        token = answer.get("token")
        if (
            status != 201
            or not isinstance(token, str)
            or not token.startswith(TOKEN_PREFIX)
        ):
            step = f"mint the token for MCP of {TOUR_USER.name}"
            raise RuntimeError(_refusal(step, status, answer))
        return token

    def names(self, token: str, user: LabUser) -> bool:
        """Whether `token` is a token for MCP the daemon takes as `user`,
        with its role and environments."""
        if not token.startswith(TOKEN_PREFIX):
            return False
        status, who = self.request("/api/mcp/principal", token=token)
        return (
            status == 200
            and who.get("username") == user.name
            and who.get("role") == user.role
            and who.get("environments") == user.environments
        )

    def call(self, path: str, payload: dict, step: str) -> None:
        status, answer = self.request(path, payload)
        if status != 200:
            raise RuntimeError(_refusal(step, status, answer))

    def knows(self, token: str, user: LabUser) -> bool:
        """Whether the daemon knows `token` as `user`, with its role and
        environments."""
        if not token.startswith(TOKEN_PREFIX):
            return False
        status, me = self.request("/api/me", token=token)
        return (
            status == 200
            and me.get("authenticated") is True
            and me.get("username") == user.name
            and me.get("role") == user.role
            and me.get("env_scopes") == user.environments
        )

    def request(
        self, path: str, payload: dict | None = None, *, token: str | None = None
    ) -> tuple[int, dict]:
        """GET, or POST `payload`; the status and the JSON answer."""
        request = Request(
            self.url + path,
            data=None if payload is None else json.dumps(payload).encode(),
            headers={"Content-Type": "application/json"},
            method="GET" if payload is None else "POST",
        )
        request.add_unredirected_header(
            "Authorization", "Bearer " + (token or self.admin_token)
        )
        return self._open(request)

    def _open(self, request: Request) -> tuple[int, dict]:
        """Send `request`; the status and the JSON answer, or {} for an
        answer that is not JSON."""
        try:
            # KRONIKA_URL is the fixed http address of tumultd in the compose file.
            with OPENER.open(request, timeout=TIMEOUT_S) as response:  # nosec B310
                return response.status, _json(response.read())
        except HTTPError as exc:
            return exc.code, _json(exc.read())
        except (URLError, OSError) as exc:
            reason = getattr(exc, "reason", exc)
            raise RuntimeError(
                f"Krönika at {self.url} did not answer ({reason})"
            ) from exc


def _json(data: bytes) -> dict:
    try:
        value = json.loads(data)
    except ValueError:
        return {}
    return value if isinstance(value, dict) else {}


def _publish(path: Path, token: str, owner: tuple[int, int]) -> None:
    """Write the token for the labs and the next setup alone, in one step."""
    temporary = path.with_name(path.name + ".tmp")
    temporary.unlink(missing_ok=True)
    descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o640)
    with os.fdopen(descriptor, "w") as handle:
        handle.write(token + "\n")
    os.chmod(temporary, 0o640)
    os.chown(temporary, *owner)
    temporary.replace(path)


if __name__ == "__main__":
    main(sys.argv[1:])
