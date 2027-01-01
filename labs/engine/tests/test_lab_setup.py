"""lab-setup makes the users of the learn labs in Krönika and the token of the labs,
sends 14 days of made-up traffic for each lab SLO, saves the SLO of each lab
target there as a draft, and has the reviewer activate it.

The daemon here is a small HTTP server on 127.0.0.1 that keeps users,
tokens and SLOs as tumultd does, for the routes setup calls: only admin
lists and makes users and tokens, an approver activates an SLO of its
environments, and the one who saved a draft may not activate it. Its
OTLP/HTTP route takes trace requests with the ingest token only. The
counts those requests give an SLO in the real daemon are proven by the API
test tumult-api/tests/api/lab_slo_traffic.rs.
"""

import json
import os
import re
import shutil
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest
import yaml

import lab_setup

ADMIN = "kro_demo_seed_admin_token_for_the_tests"
# The token of the OTLP routes of the daemon, KRONIKA_INGEST_TOKEN.
INGEST = "kro_demo_ingest_token_for_the_tests"
# 2026-12-10T10:00:00Z: the traffic of each day is of the days before it.
NOW_S = 1796896800
DAY_S = 86400
# The password of every person of a new demo, DEMO_PASSWORD.
PASSWORD = "admin"
OWNER = (os.getuid(), os.getgid())
USER_PATH = re.compile(r"^/api/users/([^/]+)/(role|scopes)$")
SLO_PATH = re.compile(r"^/api/slos/([^/]+)(/activate)?$")
REVOKE_PATH = re.compile(r"^/api/tokens/([^/]+)/revoke$")
DAY_NS = 86_400 * 1_000_000_000
# The limits of tumultd for tokens for MCP: how many live ones a user has,
# and how many days one lives.
MCP_TOKENS_AT_MOST = 20
MCP_DAYS_AT_MOST = 90
ROLES = ("viewer", "operator", "approver", "admin")
# What the daemon makes up for a user with no password in the request.
GENERATED = "generated-by-the-daemon"
# The first admin of the daemon, whose bootstrap token setup gets.
ADMIN_USER = {"id": "id-admin", "username": "admin", "role": "admin", "env_scopes": []}
REPO = Path(__file__).resolve().parents[3]
# The one SLO file of each lab target, by the name compose mounts it under.
LAB_SLOS = {
    "checkout.slo.yaml": REPO / "perf-lab/perflab/slos/checkout.slo.yaml",
    "orders.slo.yaml": REPO / "dr-lab/drlab/slos/orders.slo.yaml",
    "teaching-api.slo.yaml": REPO / "chaos-lab/agent/slos/teaching-api.slo.yaml",
}
LAB_SLO_IDS = [
    "lab-checkout-availability",
    "lab-orders-availability",
    "lab-teaching-api-availability",
]


def _at_least(user: dict, role: str) -> bool:
    return ROLES.index(user["role"]) >= ROLES.index(role)


class Daemon:
    """tumultd as setup sees it: users, their roles and scopes, tokens and
    SLOs with their status."""

    def __init__(self) -> None:
        self.users: dict[str, dict] = {}
        self.tokens: dict[str, str] = {}
        # Each minted token: its id, name, owner, expiry and whether it is
        # revoked.
        self.minted: dict[str, dict] = {}
        self.slos: dict[str, dict] = {}
        # Each SLO: its status, who saved its newest draft and who activated it.
        self.states: dict[str, dict] = {}
        self.calls: list[tuple[str, str]] = []
        # The body of each trace request the OTLP route took, in order.
        self.traces: list[bytes] = []
        # How many trace requests the OTLP route takes before it answers
        # 503 to each, as a daemon that stops part way; None for no end.
        self.traces_until: int | None = None
        self.refuse: dict[tuple[str, str], int] = {}
        self.redirect: str | None = None
        # An activation answers 200 and keeps the draft.
        self.keep_drafts = False
        # The text of each experiment that was registered, once.
        self.experiments: list[str] = []
        # Why the daemon takes no experiment, when it takes none.
        self.not_valid: str | None = None
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                daemon.answer(self, "GET")

            def do_POST(self) -> None:
                daemon.answer(self, "POST")

            def log_message(self, *args) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def close(self) -> None:
        if not self.thread.is_alive():
            return
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()

    def add_user(self, name: str, role: str, scopes: list[str], password: str):
        self.users[name] = {
            "id": f"id-{name}",
            "username": name,
            "role": role,
            "env_scopes": scopes,
            "password": password,
        }

    def answer(self, handler: BaseHTTPRequestHandler, method: str) -> None:
        path = handler.path
        self.calls.append((method, path))
        size = int(handler.headers.get("Content-Length") or 0)
        raw = handler.rfile.read(size)
        bearer = (handler.headers.get("Authorization") or "").removeprefix("Bearer ")
        if path == "/v1/traces":
            kind = handler.headers.get("Content-Type")
            status, answer = self.take_traces(method, raw, bearer, kind)
        else:
            status, answer = self.route(method, path, json.loads(raw or b"{}"), bearer)
        data = json.dumps(answer).encode()
        handler.send_response(status)
        if status in {301, 302, 307}:
            handler.send_header("Location", self.redirect or "/")
        handler.send_header("Content-Type", "application/json")
        handler.send_header("Content-Length", str(len(data)))
        handler.end_headers()
        handler.wfile.write(data)

    def take_traces(self, method: str, raw: bytes, bearer: str, kind: str | None):
        """The OTLP/HTTP route of traces: protobuf, with the ingest token."""
        if (method, "/v1/traces") in self.refuse:
            return self.refuse[(method, "/v1/traces")], {"error": "refused by the test"}
        if bearer != INGEST:
            return 401, {"error": "unauthorized"}
        if method != "POST" or kind != "application/x-protobuf":
            return 415, {"error": "protobuf only"}
        if self.traces_until is not None and len(self.traces) >= self.traces_until:
            return 503, {"error": "stopped by the test"}
        self.traces.append(raw)
        return 200, {}

    def by_id(self, user_id: str) -> dict | None:
        return next((u for u in self.users.values() if u["id"] == user_id), None)

    def caller(self, bearer: str) -> dict | None:
        """The user of a bearer token: admin for the bootstrap token, else
        the owner of a minted token that is not revoked or past its expiry."""
        if bearer == ADMIN:
            return ADMIN_USER
        row = self.minted.get(bearer)
        if row is None or row["revoked"]:
            return None
        expires = row["expires_at_ns"]
        if expires is not None and expires <= time.time_ns():
            return None
        return self.by_id(row["user_id"])

    def route(self, method: str, path: str, body: dict, bearer: str):
        if self.redirect:
            return 302, {}
        if (method, path) in self.refuse:
            return self.refuse[(method, path)], {"error": "refused by the test"}
        if path == "/api/me":
            user = self.by_id(self.tokens.get(bearer, ""))
            if user is None:
                return 401, {"authenticated": False}
            return 200, {
                "authenticated": True,
                "username": user["username"],
                "role": user["role"],
                "env_scopes": user["env_scopes"],
            }
        caller = self.caller(bearer)
        if caller is None:
            return 401, {"error": "unauthorized"}
        # A token for MCP opens this route and no other of setup, and a
        # token for the API opens every route but this one.
        for_mcp = self.minted.get(bearer, {}).get("kind") == "mcp"
        if for_mcp != (path == "/api/mcp/principal"):
            return 401, {"error": "unauthorized"}
        if for_mcp:
            return 200, {
                "user_id": caller["id"],
                "username": caller["username"],
                "role": caller["role"],
                "environments": caller["env_scopes"],
            }
        matched = SLO_PATH.match(path)
        if matched:
            return self.slo_route(method, matched[1], bool(matched[2]), caller)
        if caller is not ADMIN_USER:
            return 403, {"error": "admin only"}
        if (method, path) == ("POST", "/api/runs/validate"):
            if self.not_valid:
                return 200, {"valid": False, "error": self.not_valid}
            is_new = body["toon"] not in self.experiments
            if is_new:
                self.experiments.append(body["toon"])
            return 200, {"valid": True, "registered": is_new}
        if (method, path) == ("GET", "/api/users"):
            listed = [
                {k: v for k, v in u.items() if k != "password"}
                for u in self.users.values()
            ]
            return 200, {"users": listed}
        if (method, path) == ("POST", "/api/users"):
            name = body["username"]
            if name in self.users:
                return 409, {"error": "username exists"}
            password = body.get("password") or GENERATED
            self.add_user(name, body["role"], body.get("env_scopes") or [], password)
            return 201, {"id": self.users[name]["id"], "username": name}
        if (method, path) == ("GET", "/api/tokens"):
            return 200, {"tokens": list(self.minted.values())}
        if (method, path) == ("POST", "/api/tokens"):
            kind = body.get("kind", "api")
            if kind == "mcp":
                refused = self.refuses_mcp_token(body)
                if refused:
                    return refused
            name = body["name"].replace(" ", "-")
            token = f"kro_{name}_{len(self.tokens):04d}_minted_by_test"
            self.tokens[token] = body["user_id"]
            self.minted[token] = {
                "id": f"token-{len(self.minted)}",
                "name": body["name"],
                "user_id": body["user_id"],
                "expires_at_ns": body.get("expires_at_ns"),
                "revoked": False,
                "kind": kind,
            }
            return 201, {"id": self.minted[token]["id"], "token": token}
        if (method, path) == ("POST", "/api/slos"):
            return self.save(body, caller)
        revoked = REVOKE_PATH.match(path)
        if method == "POST" and revoked:
            row = next(
                (row for row in self.minted.values() if row["id"] == revoked[1]), None
            )
            if row is None:
                return 404, {"error": "unknown token"}
            row["revoked"] = True
            return 200, {"ok": True}
        matched = USER_PATH.match(path)
        user = self.by_id(matched[1]) if matched else None
        if user is None:
            return 404, {"error": "unknown user"}
        if matched[2] == "role":
            user["role"] = body["role"]
        else:
            user["env_scopes"] = body["environments"]
        return 200, {"ok": True}

    def refuses_mcp_token(self, body: dict):
        """The refusal of a token for MCP over a limit of tumultd, or None."""
        now = time.time_ns()
        if body["expires_at_ns"] > now + MCP_DAYS_AT_MOST * DAY_NS:
            return 400, {"error": "a token for MCP expires at most 90 days ahead"}
        if len(self.live_mcp_tokens(body["user_id"])) >= MCP_TOKENS_AT_MOST:
            return 409, {"error": "a user holds at most 20 live tokens for MCP"}
        return None

    def live_mcp_tokens(self, user_id: str) -> list[str]:
        """The tokens for MCP of the user that open tumult-mcp now."""
        return [
            token
            for token, row in self.minted.items()
            if row["user_id"] == user_id
            and row["kind"] == "mcp"
            and not row["revoked"]
            and row["expires_at_ns"] > time.time_ns()
        ]

    def save(self, body: dict, caller: dict):
        """A save that changes nothing adds no version: 200, not 201. A
        change, or a save of a retired SLO, is a new draft of the caller."""
        state = self.states.get(body["id"])
        if self.slos.get(body["id"]) == body and state["status"] != "retired":
            return 200, {"id": body["id"], "status": state["status"], "added": False}
        self.slos[body["id"]] = body
        self.states[body["id"]] = {
            "status": "draft",
            "saved_by": caller["username"],
            "decided_by": None,
        }
        return 201, {"id": body["id"], "status": "draft", "added": True}

    def slo_route(self, method: str, slo_id: str, activate: bool, caller: dict):
        """GET an SLO, or activate it: an approver of its environment who
        did not save the draft."""
        slo = self.slos.get(slo_id)
        scopes = caller["env_scopes"]
        if slo is None or (scopes and slo["environment"] not in scopes):
            return 404, {"error": f"no SLO {slo_id}"}
        state = self.states[slo_id]
        if not activate:
            # As GET /api/slos/{id} of tumultd: the newest version under slo.
            return 200, {
                "slo": {"id": slo_id, "environment": slo["environment"], **state},
                "versions": [],
            }
        if method != "POST" or not _at_least(caller, "approver"):
            return 403, {"error": "approver only"}
        if state["status"] == "draft" and not self.keep_drafts:
            if state["saved_by"] == caller["username"]:
                return 409, {"error": "the one who saved the draft may not activate it"}
            state.update(status="active", decided_by=caller["username"])
        return 200, {"id": slo_id, "status": state["status"]}


@pytest.fixture
def daemon():
    stand_in = Daemon()
    yield stand_in
    stand_in.close()


def provide(daemon: Daemon, folder: Path, password=PASSWORD) -> list[str]:
    return lab_setup.provide(
        daemon.url,
        ADMIN,
        folder,
        password,
        owner=OWNER,
        dir_owner=OWNER,
    )


def roles(daemon: Daemon) -> dict[str, tuple[str, list[str]]]:
    return {
        name: (user["role"], user["env_scopes"]) for name, user in daemon.users.items()
    }


def test_a_first_start_makes_the_lab_users_and_the_token_of_lab_runner(
    tmp_path, daemon
):
    said = provide(daemon, tmp_path)
    assert roles(daemon) == {
        "lab-runner": ("operator", []),
        "learner": ("operator", ["lab"]),
        "reviewer": ("approver", ["lab"]),
        # No scope: it approves a T3 run that admin asked for anywhere.
        "second-admin": ("admin", []),
    }
    # A person signs in with the password of the demo. lab-runner is a
    # service: it has a token, and nobody needs its password.
    assert {name: user["password"] for name, user in daemon.users.items()} == {
        "lab-runner": GENERATED,
        "learner": PASSWORD,
        "reviewer": PASSWORD,
        "second-admin": PASSWORD,
    }
    token = (tmp_path / "lab-runner.token").read_text().strip()
    assert daemon.tokens[token] == daemon.users["lab-runner"]["id"]
    assert (tmp_path / "lab-runner.token").stat().st_mode & 0o777 == 0o640
    assert tmp_path.stat().st_mode & 0o777 == 0o750
    assert not list(tmp_path.glob("*.tmp"))
    assert said == [
        "made the user lab-runner (operator, every environment)",
        "made the user learner (operator, environment lab)",
        "made the user reviewer (approver, environment lab)",
        "made the user second-admin (admin, every environment)",
        "made the token of lab-runner for the labs",
        "made the token of learner for the drill of the DR lab",
    ]


def test_the_drill_of_the_dr_lab_gets_a_token_of_learner_and_none_of_reviewer(
    tmp_path, daemon
):
    provide(daemon, tmp_path)
    token = (tmp_path / "learner.token").read_text().strip()
    # The lab enters the record of a drill as learner, with no more power
    # than learner has: an operator of the environment lab.
    assert daemon.tokens[token] == daemon.users["learner"]["id"]
    assert (tmp_path / "learner.token").stat().st_mode & 0o777 == 0o640
    # The reviewer verifies in Krönika: the labs get no token of reviewer.
    assert sorted(path.name for path in tmp_path.iterdir()) == [
        "lab-runner.token",
        "learner.token",
    ]
    assert daemon.users["reviewer"]["id"] not in daemon.tokens.values()
    assert daemon.users["second-admin"]["id"] not in daemon.tokens.values()


def test_a_second_start_keeps_the_token_and_the_passwords(tmp_path, daemon):
    provide(daemon, tmp_path)
    token = (tmp_path / "lab-runner.token").read_text()
    learner = (tmp_path / "learner.token").read_text()
    daemon.calls.clear()
    said = provide(daemon, tmp_path, "another-password")
    assert (tmp_path / "lab-runner.token").read_text() == token
    assert (tmp_path / "learner.token").read_text() == learner
    assert ("POST", "/api/tokens") not in daemon.calls
    assert len(daemon.tokens) == 2
    assert daemon.users["learner"]["password"] == PASSWORD
    assert said[-2:] == ["kept the token of lab-runner", "kept the token of learner"]


def test_a_token_of_learner_that_the_daemon_knows_as_another_user_is_replaced(
    tmp_path, daemon
):
    provide(daemon, tmp_path)
    # Another operator of the environment lab: the same role and scopes.
    daemon.add_user("lab-journey", "operator", ["lab"], "journey-password-1")
    other = "kro_of_another_user_of_the_environment_lab"
    daemon.tokens[other] = daemon.users["lab-journey"]["id"]
    (tmp_path / "learner.token").write_text(other + "\n")
    said = provide(daemon, tmp_path)
    token = (tmp_path / "learner.token").read_text().strip()
    assert daemon.tokens[token] == daemon.users["learner"]["id"]
    assert said[-1] == "made the token of learner for the drill of the DR lab"


def test_a_user_that_is_there_gets_the_role_and_scope_of_the_lab_again(
    tmp_path, daemon
):
    daemon.add_user("learner", "viewer", [], "kept-password-1")
    daemon.add_user("lab-runner", "operator", ["demo"], "kept-password-2")
    said = provide(daemon, tmp_path)
    assert roles(daemon)["learner"] == ("operator", ["lab"])
    assert roles(daemon)["lab-runner"] == ("operator", [])
    assert daemon.users["learner"]["password"] == "kept-password-1"
    assert "set the role and environments of learner" in said


def tour_token(daemon: Daemon, folder: Path) -> list[str]:
    return lab_setup.tour_token(daemon.url, ADMIN, folder, owner=OWNER)


def held(folder: Path) -> str:
    """The token of the tour in the folder of the labs."""
    return (folder / "demo-tour.token").read_text().strip()


def test_the_tour_gets_a_token_for_mcp_of_an_operator_of_its_own(tmp_path, daemon):
    before = time.time_ns()
    said = tour_token(daemon, tmp_path)
    # The least role that may start a run, in every environment, as the
    # run tool asks for. No admin and no approver.
    assert roles(daemon) == {"demo-tour": ("operator", [])}
    # A service: it has a token, and nobody needs its password.
    assert daemon.users["demo-tour"]["password"] == GENERATED
    row = daemon.minted[held(tmp_path)]
    assert (row["user_id"], row["kind"]) == ("id-demo-tour", "mcp")
    # Under the 90 days tumultd gives at most.
    assert 0 < row["expires_at_ns"] - before < 90 * DAY_NS
    assert (tmp_path / "demo-tour.token").stat().st_mode & 0o777 == 0o640
    assert not list(tmp_path.glob("*.tmp"))
    assert said == [
        "made the user demo-tour (operator, every environment)",
        "made the token for MCP of demo-tour, for the tour and make demo-check",
    ]
    assert held(tmp_path) not in " ".join(said)


def test_a_restart_keeps_the_token_of_the_tour(tmp_path, daemon):
    tour_token(daemon, tmp_path)
    first = held(tmp_path)
    # More starts than the 20 live tokens a user may hold.
    for _ in range(MCP_TOKENS_AT_MOST + 5):
        said = tour_token(daemon, tmp_path)
    assert held(tmp_path) == first
    assert len(daemon.minted) == 1
    assert said[-1] == "kept the token for MCP of demo-tour"


@pytest.mark.parametrize("days_left", [-1, 0, 29])
def test_a_token_of_the_tour_that_ended_or_ends_soon_is_replaced(
    tmp_path, daemon, days_left
):
    tour_token(daemon, tmp_path)
    first = held(tmp_path)
    daemon.minted[first]["expires_at_ns"] = time.time_ns() + days_left * DAY_NS
    tour_token(daemon, tmp_path)
    assert held(tmp_path) != first
    assert daemon.live_mcp_tokens("id-demo-tour") == [held(tmp_path)]


def test_a_token_of_the_tour_with_more_than_30_days_left_is_kept(tmp_path, daemon):
    tour_token(daemon, tmp_path)
    first = held(tmp_path)
    daemon.minted[first]["expires_at_ns"] = time.time_ns() + 31 * DAY_NS
    tour_token(daemon, tmp_path)
    assert held(tmp_path) == first


def test_a_revoked_token_of_the_tour_is_replaced(tmp_path, daemon):
    tour_token(daemon, tmp_path)
    first = held(tmp_path)
    daemon.minted[first]["revoked"] = True
    tour_token(daemon, tmp_path)
    assert daemon.live_mcp_tokens("id-demo-tour") == [held(tmp_path)]


def test_a_lost_token_of_the_tour_is_revoked_when_a_new_one_is_made(tmp_path, daemon):
    # Each start with a lost file makes a token. The one before it ends, so
    # the user never reaches the 20 live tokens it may hold.
    for _ in range(MCP_TOKENS_AT_MOST + 5):
        tour_token(daemon, tmp_path)
        (tmp_path / "demo-tour.token").unlink()
    tour_token(daemon, tmp_path)
    assert daemon.live_mcp_tokens("id-demo-tour") == [held(tmp_path)]


def test_a_new_store_of_krönika_gets_a_new_token_of_the_tour(tmp_path, daemon):
    # As after make demo-reset with the old folder still there.
    (tmp_path / "demo-tour.token").write_text("kro_of_the_store_before_the_reset\n")
    tour_token(daemon, tmp_path)
    assert held(tmp_path) in daemon.minted


def test_setup_leaves_the_tokens_others_made_for_the_user_of_the_tour(tmp_path, daemon):
    tour_token(daemon, tmp_path)
    other = "kro_made_by_an_admin_for_demo_tour"
    daemon.minted[other] = {
        **daemon.minted[held(tmp_path)],
        "id": "token-of-another",
        "name": "my agent",
    }
    daemon.minted[held(tmp_path)]["revoked"] = True
    tour_token(daemon, tmp_path)
    assert daemon.minted[other]["revoked"] is False


@pytest.mark.parametrize(
    "call,step",
    [
        (("GET", "/api/tokens"), "list the tokens"),
        (("POST", "/api/tokens"), "mint the token for MCP of demo-tour"),
    ],
)
def test_a_refusal_for_the_token_of_the_tour_stops_setup(tmp_path, daemon, call, step):
    daemon.refuse[call] = 503
    with pytest.raises(RuntimeError) as refused:
        tour_token(daemon, tmp_path)
    assert str(refused.value) == (
        f"Krönika refused to {step}: HTTP 503: refused by the test"
    )
    assert not (tmp_path / "demo-tour.token").exists()


def test_the_tokens_belong_to_the_lab_user_and_the_group_setup_reads_with():
    # lab-setup runs as root with no DAC capability, so it reads a token at
    # the next start through the group root, and the labs through the owner.
    assert lab_setup.LAB_OWNER == (10001, 0)


def test_a_token_setup_may_not_read_is_replaced(tmp_path, daemon):
    # A token of a start before this one was for user 10001 alone.
    provide(daemon, tmp_path)
    token = tmp_path / "lab-runner.token"
    before = token.read_text().strip()
    token.chmod(0)
    said = provide(daemon, tmp_path)
    after = token.read_text().strip()
    assert after != before
    assert after in daemon.tokens
    assert token.stat().st_mode & 0o777 == 0o640
    assert "made the token of lab-runner for the labs" in said


def test_a_token_the_daemon_no_longer_knows_is_replaced(tmp_path, daemon):
    (tmp_path / "lab-runner.token").write_text("kro_from_an_older_krönika_volume\n")
    provide(daemon, tmp_path)
    token = (tmp_path / "lab-runner.token").read_text().strip()
    assert token in daemon.tokens


@pytest.mark.parametrize(
    "call,status,step",
    [
        (("POST", "/api/users"), 403, "make the user lab-runner"),
        (("GET", "/api/users"), 500, "list the users"),
        (("POST", "/api/tokens"), 403, "mint the token of lab-runner"),
    ],
)
def test_a_refusal_of_the_daemon_stops_setup_with_the_step_and_status(
    tmp_path, daemon, call, status, step
):
    if call == ("GET", "/api/users"):
        daemon.add_user("lab-runner", "operator", [], "kept-password-2")
    daemon.refuse[call] = status
    with pytest.raises(RuntimeError) as refused:
        provide(daemon, tmp_path)
    assert str(refused.value) == (
        f"Krönika refused to {step}: HTTP {status}: refused by the test"
    )
    assert not (tmp_path / "lab-runner.token").exists()


def test_a_user_the_daemon_says_exists_but_does_not_list_stops_setup(tmp_path, daemon):
    daemon.refuse[("POST", "/api/users")] = 409
    with pytest.raises(RuntimeError, match="says lab-runner exists, but does not list"):
        provide(daemon, tmp_path)


def test_a_daemon_that_does_not_answer_stops_setup(tmp_path, daemon):
    daemon.close()
    with pytest.raises(RuntimeError, match=f"Krönika at {daemon.url} did not answer"):
        provide(daemon, tmp_path)


def test_the_admin_token_never_follows_a_redirect(tmp_path, daemon):
    elsewhere = Daemon()
    try:
        daemon.redirect = elsewhere.url + "/api/users"
        with pytest.raises(RuntimeError, match="HTTP 302"):
            provide(daemon, tmp_path)
        assert elsewhere.calls == []
    finally:
        elsewhere.close()


def test_main_reads_its_settings_and_exits_1_on_a_refusal(
    tmp_path, daemon, monkeypatch, capsys
):
    monkeypatch.setattr(lab_setup, "LAB_OWNER", OWNER)
    monkeypatch.setattr(lab_setup, "DIRECTORY_OWNER", OWNER)
    monkeypatch.setenv("KRONIKA_URL", daemon.url + "/")
    monkeypatch.setenv("KRONIKA_ADMIN_TOKEN", ADMIN)
    monkeypatch.setenv("LAB_TOKEN_DIR", str(tmp_path))
    monkeypatch.setenv("DEMO_PASSWORD", PASSWORD)
    lab_setup.main()
    out = capsys.readouterr().out
    assert daemon.users["learner"]["password"] == PASSWORD
    assert "lab-setup: made the token of lab-runner for the labs" in out
    assert "lab-setup: made the token for MCP of demo-tour, for the tour" in out
    assert held(tmp_path) not in out
    assert ADMIN not in out
    daemon.refuse[("GET", "/api/me")] = 500
    daemon.refuse[("POST", "/api/tokens")] = 403
    with pytest.raises(SystemExit) as stopped:
        lab_setup.main()
    assert stopped.value.code == 1
    assert "lab-setup: Krönika refused to mint the token" in capsys.readouterr().err


def test_setup_registers_the_experiment_of_the_demo_once(daemon):
    path = REPO / "demo/experiments/demo-postgres.toon"
    said = [lab_setup.register_experiment(daemon.url, ADMIN, path) for _ in range(2)]
    assert said == [
        "registered the experiment demo-postgres.toon",
        "kept the experiment demo-postgres.toon",
    ]
    assert daemon.experiments == [path.read_text(encoding="utf-8")]


def test_an_experiment_that_krönika_does_not_take_stops_setup_with_the_reason(
    tmp_path, daemon
):
    path = REPO / "demo/experiments/demo-postgres.toon"
    daemon.not_valid = "sources: the variable is not listed"
    with pytest.raises(RuntimeError, match="sources: the variable is not listed"):
        lab_setup.register_experiment(daemon.url, ADMIN, path)
    daemon.refuse[("POST", "/api/runs/validate")] = 503
    with pytest.raises(RuntimeError, match="HTTP 503: refused by the test"):
        lab_setup.register_experiment(daemon.url, ADMIN, path)
    with pytest.raises(RuntimeError, match="cannot register the experiment gone.toon"):
        lab_setup.register_experiment(daemon.url, ADMIN, tmp_path / "gone.toon")


def slo_folder(folder: Path) -> Path:
    """The SLO files of the labs in `folder`, as compose mounts them."""
    folder.mkdir()
    for name, path in LAB_SLOS.items():
        shutil.copy(path, folder / name)
    return folder


@pytest.mark.parametrize("name", LAB_SLOS)
def test_setup_reads_each_slo_file_of_the_labs_as_yaml_does(name):
    text = LAB_SLOS[name].read_text()
    assert lab_setup.slo_document(text) == yaml.safe_load(text)


@pytest.mark.parametrize(
    "text,reason",
    [
        ("id: a\n\tname: b\n", "line 2: indent with spaces"),
        ("id: {a: 1}\n", "line 1: a value the SLO files of the labs do not use"),
        ("id: a # a note\n", "line 1: a value the SLO files of the labs do not use"),
        ("id: a\n    name: b\n", "line 2: an indent the line before does not open"),
        ("- a\n", "line 1: a list item that is no key and value"),
        ("id a\n", "line 1: no key and value"),
        ("id: a\nid: b\n", "line 2: the key id twice"),
        ("", "the file holds no SLO"),
    ],
)
def test_an_slo_file_setup_cannot_read_is_refused_with_its_line(text, reason):
    with pytest.raises(ValueError, match=reason):
        lab_setup.slo_document(text)


def test_setup_saves_the_slo_of_each_lab_target_as_a_draft_in_the_lab(tmp_path, daemon):
    said = lab_setup.save_slos(daemon.url, ADMIN, slo_folder(tmp_path / "slos"))
    files = {name: yaml.safe_load(path.read_text()) for name, path in LAB_SLOS.items()}
    assert daemon.slos == {slo["id"]: slo for slo in files.values()}
    # Each in the environment lab, for a function of Tumult Learning Lab.
    assert {slo["environment"] for slo in daemon.slos.values()} == {"lab"}
    assert sorted(slo["function"] for slo in daemon.slos.values()) == [
        "lab-0001",
        "lab-0002",
        "lab-0003",
    ]
    assert said == [
        "saved the SLO lab-checkout-availability as a draft in environment lab",
        "saved the SLO lab-orders-availability as a draft in environment lab",
        "saved the SLO lab-teaching-api-availability as a draft in environment lab",
    ]


def test_a_second_start_keeps_the_slos_krönika_holds(tmp_path, daemon):
    folder = slo_folder(tmp_path / "slos")
    lab_setup.save_slos(daemon.url, ADMIN, folder)
    said = lab_setup.save_slos(daemon.url, ADMIN, folder)
    assert said == [
        "kept the SLO lab-checkout-availability",
        "kept the SLO lab-orders-availability",
        "kept the SLO lab-teaching-api-availability",
    ]


def test_a_refused_slo_stops_setup_with_the_reason(tmp_path, daemon):
    daemon.refuse[("POST", "/api/slos")] = 400
    with pytest.raises(RuntimeError) as refused:
        lab_setup.save_slos(daemon.url, ADMIN, slo_folder(tmp_path / "slos"))
    assert str(refused.value) == (
        "Krönika refused to save the SLO lab-checkout-availability: HTTP 400: "
        "refused by the test"
    )


def test_an_slo_file_setup_cannot_read_stops_setup_and_names_it(tmp_path, daemon):
    folder = tmp_path / "slos"
    folder.mkdir()
    (folder / "broken.slo.yaml").write_text("id: {a: 1}\n")
    with pytest.raises(RuntimeError) as refused:
        lab_setup.save_slos(daemon.url, ADMIN, folder)
    assert str(refused.value) == (
        "cannot read the SLO file broken.slo.yaml: line 1: a value the SLO "
        "files of the labs do not use"
    )
    assert daemon.slos == {}


def test_main_saves_the_slos_of_its_folder_after_the_users_and_the_reviewer_activates_them(
    tmp_path, daemon, monkeypatch, capsys
):
    monkeypatch.setattr(lab_setup, "LAB_OWNER", OWNER)
    monkeypatch.setattr(lab_setup, "DIRECTORY_OWNER", OWNER)
    monkeypatch.setenv("KRONIKA_URL", daemon.url)
    monkeypatch.setenv("KRONIKA_ADMIN_TOKEN", ADMIN)
    monkeypatch.setenv("LAB_TOKEN_DIR", str(tmp_path / "tokens"))
    monkeypatch.setenv("DEMO_PASSWORD", PASSWORD)
    monkeypatch.setenv("KRONIKA_INGEST_TOKEN", INGEST)
    (tmp_path / "tokens").mkdir()
    monkeypatch.setenv("LAB_SLO_DIR", str(slo_folder(tmp_path / "slos")))
    experiment = REPO / "demo/experiments/demo-postgres.toon"
    monkeypatch.setenv("DEMO_EXPERIMENT_FILE", str(experiment))
    lab_setup.main()
    lines = capsys.readouterr().out.splitlines()
    assert "lab-setup: registered the experiment demo-postgres.toon" in lines
    # The traffic of each SLO comes before that SLO is saved.
    assert lines[-8] == (
        "lab-setup: sent 14 days of made-up traffic of chaos-target for the SLO "
        "lab-teaching-api-availability, with one bad day 3 days ago"
    )
    assert len(daemon.traces) == 3 * 14
    assert lines[-7] == (
        "lab-setup: saved the SLO lab-teaching-api-availability as a draft in "
        "environment lab"
    )
    assert lines[-4] == "lab-setup: kept the SLO lab-teaching-api-availability"
    assert lines[-1] == (
        "lab-setup: reviewer activated the SLO lab-teaching-api-availability "
        "in environment lab"
    )
    assert len(daemon.slos) == 3
    assert {state["status"] for state in daemon.states.values()} == {"active"}


def test_main_without_a_folder_of_slos_says_it_saves_none(
    tmp_path, daemon, monkeypatch, capsys
):
    monkeypatch.setattr(lab_setup, "LAB_OWNER", OWNER)
    monkeypatch.setattr(lab_setup, "DIRECTORY_OWNER", OWNER)
    monkeypatch.setenv("KRONIKA_URL", daemon.url)
    monkeypatch.setenv("KRONIKA_ADMIN_TOKEN", ADMIN)
    monkeypatch.setenv("LAB_TOKEN_DIR", str(tmp_path))
    monkeypatch.setenv("DEMO_PASSWORD", PASSWORD)
    monkeypatch.delenv("LAB_SLO_DIR", raising=False)
    lab_setup.main()
    assert capsys.readouterr().out.splitlines()[-1] == (
        "lab-setup: saved no SLO: LAB_SLO_DIR names no folder"
    )
    assert daemon.slos == {}


def set_up(daemon: Daemon, tmp_path: Path) -> list[str]:
    """What setup does at a start: the users and tokens, then the made-up
    traffic of each lab SLO, then the SLOs saved and activated."""
    tokens = tmp_path / "tokens"
    tokens.mkdir(exist_ok=True)
    folder = tmp_path / "slos"
    if not folder.exists():
        slo_folder(folder)
    said = provide(daemon, tokens)
    said += lab_setup.send_traffic(daemon.url, ADMIN, INGEST, folder, NOW_S)
    said += lab_setup.save_slos(daemon.url, ADMIN, folder)
    return said + lab_setup.activate_slos(daemon.url, ADMIN, folder)


def test_the_reviewer_activates_each_lab_slo_that_admin_saved(tmp_path, daemon):
    said = set_up(daemon, tmp_path)
    assert {
        slo_id: (state["status"], state["saved_by"], state["decided_by"])
        for slo_id, state in daemon.states.items()
    } == {slo_id: ("active", "admin", "reviewer") for slo_id in LAB_SLO_IDS}
    assert said[-3:] == [
        f"reviewer activated the SLO {slo_id} in environment lab"
        for slo_id in LAB_SLO_IDS
    ]


def test_the_token_of_the_reviewer_is_short_lived_revoked_and_never_written(
    tmp_path, daemon
):
    before = time.time_ns()
    set_up(daemon, tmp_path)
    reviewer = daemon.users["reviewer"]["id"]
    rows = [row for row in daemon.minted.values() if row["user_id"] == reviewer]
    assert len(rows) == 1
    assert rows[0]["revoked"] is True
    assert before < rows[0]["expires_at_ns"] <= time.time_ns() + 300 * 10**9
    # The labs never get a token of reviewer: the sign-off stays a person's.
    assert sorted(path.name for path in (tmp_path / "tokens").iterdir()) == [
        "lab-runner.token",
        "learner.token",
    ]


def test_a_second_setup_keeps_the_active_slos_and_mints_no_token_of_reviewer(
    tmp_path, daemon
):
    set_up(daemon, tmp_path)
    minted = len(daemon.minted)
    daemon.calls.clear()
    said = set_up(daemon, tmp_path)
    assert len(daemon.minted) == minted
    assert not [call for call in daemon.calls if call[1].endswith("/activate")]
    assert said[-3:] == [f"kept the active SLO {slo_id}" for slo_id in LAB_SLO_IDS]
    assert {state["status"] for state in daemon.states.values()} == {"active"}


def test_setup_after_a_reset_of_krönika_activates_the_slos_again(tmp_path, daemon):
    set_up(daemon, tmp_path)
    fresh = Daemon()
    try:
        said = set_up(fresh, tmp_path)
        assert {state["status"] for state in fresh.states.values()} == {"active"}
        assert said[-1] == (
            "reviewer activated the SLO lab-teaching-api-availability in "
            "environment lab"
        )
    finally:
        fresh.close()


def test_a_changed_slo_file_is_a_new_draft_that_the_reviewer_activates(
    tmp_path, daemon
):
    set_up(daemon, tmp_path)
    checkout = tmp_path / "slos" / "checkout.slo.yaml"
    checkout.write_text(checkout.read_text().replace("target: 0.995", "target: 0.99"))
    said = set_up(daemon, tmp_path)
    assert said[-3:] == [
        "reviewer activated the SLO lab-checkout-availability in environment lab",
        "kept the active SLO lab-orders-availability",
        "kept the active SLO lab-teaching-api-availability",
    ]
    assert daemon.states["lab-checkout-availability"]["status"] == "active"


def test_without_a_user_reviewer_setup_activates_nothing_and_says_so(tmp_path, daemon):
    folder = slo_folder(tmp_path / "slos")
    lab_setup.save_slos(daemon.url, ADMIN, folder)
    said = lab_setup.activate_slos(daemon.url, ADMIN, folder)
    assert {state["status"] for state in daemon.states.values()} == {"draft"}
    assert said[-1] == (
        "did not activate the SLOs lab-checkout-availability, "
        "lab-orders-availability, lab-teaching-api-availability: there is no "
        "user reviewer"
    )


def test_a_refused_activation_stops_setup_and_the_token_is_still_revoked(
    tmp_path, daemon
):
    daemon.refuse[("POST", "/api/slos/lab-orders-availability/activate")] = 409
    with pytest.raises(RuntimeError) as refused:
        set_up(daemon, tmp_path)
    assert str(refused.value) == (
        "Krönika refused to activate the SLO lab-orders-availability as "
        "reviewer: HTTP 409: refused by the test"
    )
    assert [row["revoked"] for row in daemon.minted.values()][-1] is True


def test_an_activation_whose_answer_does_not_say_active_stops_setup(tmp_path, daemon):
    daemon.keep_drafts = True
    with pytest.raises(RuntimeError) as refused:
        set_up(daemon, tmp_path)
    assert str(refused.value) == (
        "Krönika refused to activate the SLO lab-checkout-availability as "
        "reviewer: HTTP 200: it says draft, not active"
    )


def test_an_slo_file_of_another_environment_is_refused_before_any_save(
    tmp_path, daemon
):
    folder = slo_folder(tmp_path / "slos")
    orders = folder / "orders.slo.yaml"
    orders.write_text(
        orders.read_text().replace("environment: lab", "environment: demo")
    )
    for step in (lab_setup.save_slos, lab_setup.activate_slos):
        with pytest.raises(RuntimeError) as refused:
            step(daemon.url, ADMIN, folder)
        assert str(refused.value) == (
            "cannot read the SLO file orders.slo.yaml: it names the environment "
            "demo, and a lab SLO is of the environment lab"
        )
    assert daemon.slos == {}


def test_each_lab_slo_serves_a_function_of_tumult_learning_lab():
    org = yaml.safe_load((REPO / "demo/kronika/org.yaml").read_text())
    entities = {item["name"]: item["lei"] for item in org["legal_entities"]}
    functions = {item["id"]: item["lei"] for item in org["functions"]}
    for path in LAB_SLOS.values():
        slo = yaml.safe_load(path.read_text())
        assert slo["environment"] == "lab"
        assert functions[slo["function"]] == entities["Tumult Learning Lab"]


@pytest.mark.parametrize(
    "call,status,step",
    [
        (("GET", "/api/slos/lab-checkout-availability"), 404, "read the SLO"),
        (("POST", "/api/tokens"), 403, "mint the token of reviewer"),
        (("POST", "/api/tokens/token-2/revoke"), 500, "revoke the token of reviewer"),
    ],
)
def test_a_refusal_while_activating_stops_setup_with_the_step(
    tmp_path, daemon, call, status, step
):
    tokens = tmp_path / "tokens"
    tokens.mkdir()
    folder = slo_folder(tmp_path / "slos")
    provide(daemon, tokens)
    lab_setup.save_slos(daemon.url, ADMIN, folder)
    daemon.refuse[call] = status
    with pytest.raises(RuntimeError, match=f"Krönika refused to {step}.*HTTP {status}"):
        lab_setup.activate_slos(daemon.url, ADMIN, folder)


# The made-up traffic of the lab SLOs. Each request is read back from its
# protobuf bytes here, field by field, as the OTLP/HTTP route reads it.

DAYS = 14
BAD_DAY = 3
EVENTS_A_DAY = 288


def _varint(data: bytes, at: int) -> tuple[int, int]:
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if not byte & 0x80:
            return value, at


def fields(data: bytes) -> list[tuple[int, int | bytes]]:
    """The number and the value of each field of a protobuf message."""
    at, found = 0, []
    while at < len(data):
        tag, at = _varint(data, at)
        number, wire = tag >> 3, tag & 7
        value: int | bytes
        if wire == 0:
            value, at = _varint(data, at)
        elif wire == 1:
            value = int.from_bytes(data[at : at + 8], "little")
            at += 8
        else:
            assert wire == 2, f"wire type {wire}"
            size, at = _varint(data, at)
            value = data[at : at + size]
            assert len(value) == size, "a field runs past the end of the message"
            at += size
        found.append((number, value))
    return found


def attributes(pairs: list) -> dict:
    """The attributes of a list of KeyValue messages."""
    found = {}
    for pair in pairs:
        (_, key), (_, value) = fields(pair)
        ((_, inner),) = fields(value)
        found[key.decode()] = inner.decode() if isinstance(inner, bytes) else inner
    return found


def decoded(request: bytes) -> tuple[dict, list[dict]]:
    """The attributes of the resource and the spans of one trace request."""
    ((number, resource_spans),) = fields(request)
    assert number == 1
    (_, resource), (_, scope_spans) = fields(resource_spans)
    spans = []
    for _, span in fields(scope_spans):
        got: dict[int, list] = {}
        for key, value in fields(span):
            got.setdefault(key, []).append(value)
        spans.append(
            {
                "ids": (got[1][0], got[2][0]),
                "parent": got.get(4),
                "name": got[5][0].decode(),
                "kind": got[6][0],
                "start_ns": got[7][0],
                "end_ns": got[8][0],
                "error": 15 in got and fields(got[15][0]) == [(3, 2)],
                **attributes(got[9]),
            }
        )
    return attributes([value for _, value in fields(resource)]), spans


def days_of(daemon: Daemon, slo_id: str) -> dict[int, tuple[dict, list[dict]]]:
    """The requests setup sent for the SLO `slo_id`, by days ago."""
    place = LAB_SLO_IDS.index(slo_id) * DAYS
    sent = daemon.traces[place : place + DAYS]
    return {
        ago: decoded(body) for ago, body in zip(range(DAYS, 0, -1), sent, strict=True)
    }


def test_setup_sends_14_days_of_made_up_traffic_for_each_lab_slo_before_it_saves_them(
    tmp_path, daemon
):
    said = set_up(daemon, tmp_path)
    assert len(daemon.traces) == 3 * DAYS
    posts = [
        path
        for method, path in daemon.calls
        if method == "POST" and path in {"/v1/traces", "/api/slos"}
    ]
    # The traffic of each SLO, then that SLO is saved; then the three are
    # kept.
    assert posts == (["/v1/traces"] * DAYS + ["/api/slos"]) * 3 + ["/api/slos"] * 3
    assert [line for line in said if line.startswith("sent ")] == [
        f"sent 14 days of made-up traffic of {service} for the SLO {slo_id}, "
        "with one bad day 3 days ago"
        for service, slo_id in zip(
            ["shop", "dr-orders", "chaos-target"], LAB_SLO_IDS, strict=True
        )
    ]


def test_the_traffic_is_entry_spans_of_the_service_and_operation_of_each_slo_in_the_lab(
    tmp_path, daemon
):
    lab_setup.send_traffic(
        daemon.url, ADMIN, INGEST, slo_folder(tmp_path / "slos"), NOW_S
    )
    ids = set()
    for path in LAB_SLOS.values():
        slo = yaml.safe_load(path.read_text())
        for ago, (resource, spans) in days_of(daemon, slo["id"]).items():
            # The service and the environment the SLO selects, never demo.
            assert resource == {
                "service.name": slo["service"],
                "deployment.environment.name": "lab",
            }
            first_ns = (NOW_S // DAY_S - ago) * DAY_S * 10**9
            assert len(spans) == EVENTS_A_DAY
            for span in spans:
                # A root span of kind server, named as the operation the SLI reads.
                assert [span["name"]] == slo["sli"]["operations"]
                assert (span["kind"], span["parent"]) == (2, None)
                assert first_ns <= span["start_ns"] < span["end_ns"]
                assert span["start_ns"] < first_ns + DAY_S * 10**9
                assert span["http.response.status_code"] in {200, 500}
                assert span["error"] == (span["http.response.status_code"] == 500)
                ids.add(span["ids"])
    assert len(ids) == 3 * DAYS * EVENTS_A_DAY


@pytest.mark.parametrize(
    "slo_id,on_the_bad_day",
    [
        ("lab-checkout-availability", 12),
        ("lab-orders-availability", 6),
        ("lab-teaching-api-availability", 6),
    ],
)
def test_only_the_bad_day_3_days_ago_has_failed_events(
    tmp_path, daemon, slo_id, on_the_bad_day
):
    lab_setup.send_traffic(
        daemon.url, ADMIN, INGEST, slo_folder(tmp_path / "slos"), NOW_S
    )
    found = {
        ago: sum(span["error"] for span in spans)
        for ago, (_, spans) in days_of(daemon, slo_id).items()
    }
    assert found == {
        ago: on_the_bad_day if ago == BAD_DAY else 0 for ago in range(1, DAYS + 1)
    }


def test_a_second_setup_sends_no_second_copy_of_the_traffic(tmp_path, daemon):
    set_up(daemon, tmp_path)
    said = set_up(daemon, tmp_path)
    assert len(daemon.traces) == 3 * DAYS
    assert [line for line in said if line.startswith("sent ")] == [
        f"sent no made-up traffic for the SLO {slo_id}: Krönika holds the SLO "
        "already"
        for slo_id in LAB_SLO_IDS
    ]


def test_a_setup_cut_short_after_the_traffic_of_one_slo_sends_it_once(tmp_path, daemon):
    # Krönika takes the days of the first SLO, then stops answering.
    daemon.traces_until = DAYS
    with pytest.raises(RuntimeError, match="HTTP 503"):
        set_up(daemon, tmp_path)
    # The SLO whose traffic went in is saved, so the next start knows.
    assert list(daemon.slos) == [LAB_SLO_IDS[0]]
    daemon.traces_until = None
    set_up(daemon, tmp_path)
    assert len(daemon.traces) == 3 * DAYS
    assert len(set(daemon.traces)) == 3 * DAYS


def test_setup_after_a_reset_of_krönika_sends_the_same_traffic_again(tmp_path, daemon):
    set_up(daemon, tmp_path)
    fresh = Daemon()
    try:
        set_up(fresh, tmp_path)
        assert fresh.traces == daemon.traces
    finally:
        fresh.close()


def test_without_the_ingest_token_setup_sends_no_traffic_and_says_why(tmp_path, daemon):
    said = lab_setup.send_traffic(
        daemon.url, ADMIN, "", slo_folder(tmp_path / "slos"), NOW_S
    )
    assert daemon.traces == []
    assert said == [
        "sent no made-up traffic: KRONIKA_INGEST_TOKEN is empty, so the window "
        "of each lab SLO holds no event"
    ]


def test_an_slo_with_no_made_up_traffic_gets_none_and_setup_says_so(tmp_path, daemon):
    folder = slo_folder(tmp_path / "slos")
    orders = (folder / "orders.slo.yaml").read_text()
    (folder / "zz-extra.slo.yaml").write_text(
        orders.replace("id: lab-orders-availability", "id: lab-extra-availability")
    )
    said = lab_setup.send_traffic(daemon.url, ADMIN, INGEST, folder, NOW_S)
    assert len(daemon.traces) == 3 * DAYS
    assert said[-1] == (
        "sent no made-up traffic for the SLO lab-extra-availability: setup makes "
        "up traffic for the SLOs lab-checkout-availability, "
        "lab-orders-availability and lab-teaching-api-availability only"
    )


@pytest.mark.parametrize(
    "call,status,step",
    [
        (
            ("POST", "/v1/traces"),
            401,
            "take the made-up traffic of the SLO lab-checkout-availability",
        ),
        (
            ("GET", "/api/slos/lab-checkout-availability"),
            500,
            "read the SLO lab-checkout-availability",
        ),
    ],
)
def test_a_refusal_while_sending_traffic_stops_setup_before_any_slo_is_saved(
    tmp_path, daemon, call, status, step
):
    daemon.refuse[call] = status
    with pytest.raises(RuntimeError) as refused:
        set_up(daemon, tmp_path)
    assert str(refused.value) == (
        f"Krönika refused to {step}: HTTP {status}: refused by the test"
    )
    assert daemon.slos == {}


def test_write_traffic_writes_the_requests_setup_sends(tmp_path, daemon):
    folder = slo_folder(tmp_path / "slos")
    # An SLO setup makes up no traffic for gets no file.
    orders = (folder / "orders.slo.yaml").read_text()
    (folder / "zz-extra.slo.yaml").write_text(
        orders.replace("id: lab-orders-availability", "id: lab-extra-availability")
    )
    out = tmp_path / "traffic"
    lab_setup.main(["--write-traffic", str(folder), str(out), str(NOW_S)])
    lab_setup.send_traffic(daemon.url, ADMIN, INGEST, folder, NOW_S)
    names = [
        f"{slo_id}.{ago:02d}-days-ago.pb"
        for slo_id in LAB_SLO_IDS
        for ago in range(DAYS, 0, -1)
    ]
    assert sorted(path.name for path in out.iterdir()) == sorted(names)
    assert [(out / name).read_bytes() for name in names] == daemon.traces


def test_an_slo_that_names_no_operation_gets_spans_named_as_its_service():
    # Such an SLI reads every entry span of the service, whatever its name.
    slo = {"id": "x", "service": "shop", "environment": "lab", "sli": {}}
    request = lab_setup.day_request(slo, 0, BAD_DAY, NOW_S, 0)
    resource, spans = decoded(request)
    assert resource["service.name"] == "shop"
    assert {span["name"] for span in spans} == {"shop"}
    assert not any(span["error"] for span in spans)


def test_setup_named_with_other_arguments_says_how_to_call_it(capsys):
    with pytest.raises(SystemExit) as stopped:
        lab_setup.main(["--write-traffic", "only-a-folder"])
    assert stopped.value.code == 2
    assert capsys.readouterr().err == (
        "usage: lab_setup.py [--write-traffic SLO_DIR OUT_DIR NOW_S]\n"
    )
