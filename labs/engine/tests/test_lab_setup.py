"""lab-setup makes the users of the learn labs in Krönika and the token of the labs,
saves the SLO of each lab target there as a draft, and has the reviewer
activate it.

The daemon here is a small HTTP server on 127.0.0.1 that keeps users,
tokens and SLOs as tumultd does, for the routes setup calls: only admin
lists and makes users and tokens, an approver activates an SLO of its
environments, and the one who saved a draft may not activate it.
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
PASSWORDS = {"learner": "learner-first-password", "reviewer": "reviewer-first-pw"}
OWNER = (os.getuid(), os.getgid())
USER_PATH = re.compile(r"^/api/users/([^/]+)/(role|scopes)$")
SLO_PATH = re.compile(r"^/api/slos/([^/]+)(/activate)?$")
REVOKE_PATH = re.compile(r"^/api/tokens/([^/]+)/revoke$")
ROLES = ("viewer", "operator", "approver", "admin")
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
        self.refuse: dict[tuple[str, str], int] = {}
        self.redirect: str | None = None
        # An activation answers 200 and keeps the draft.
        self.keep_drafts = False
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
        body = json.loads(handler.rfile.read(size) or b"{}")
        bearer = (handler.headers.get("Authorization") or "").removeprefix("Bearer ")
        status, answer = self.route(method, path, body, bearer)
        data = json.dumps(answer).encode()
        handler.send_response(status)
        if status in {301, 302, 307}:
            handler.send_header("Location", self.redirect or "/")
        handler.send_header("Content-Type", "application/json")
        handler.send_header("Content-Length", str(len(data)))
        handler.end_headers()
        handler.wfile.write(data)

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
        matched = SLO_PATH.match(path)
        if matched:
            return self.slo_route(method, matched[1], bool(matched[2]), caller)
        if caller is not ADMIN_USER:
            return 403, {"error": "admin only"}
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
            password = body.get("password") or "generated-one-time"
            if len(password) < 12:
                return 400, {"error": "password must be at least 12 characters"}
            self.add_user(name, body["role"], body.get("env_scopes") or [], password)
            return 201, {"id": self.users[name]["id"], "username": name}
        if (method, path) == ("POST", "/api/tokens"):
            name = body["name"].replace(" ", "-")
            token = f"kro_{name}_{len(self.tokens):04d}_minted_by_test"
            self.tokens[token] = body["user_id"]
            self.minted[token] = {
                "id": f"token-{len(self.minted)}",
                "name": body["name"],
                "user_id": body["user_id"],
                "expires_at_ns": body.get("expires_at_ns"),
                "revoked": False,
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


def provide(daemon: Daemon, folder: Path, passwords=PASSWORDS) -> list[str]:
    return lab_setup.provide(
        daemon.url,
        ADMIN,
        folder,
        passwords,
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
    }
    assert daemon.users["learner"]["password"] == PASSWORDS["learner"]
    assert daemon.users["reviewer"]["password"] == PASSWORDS["reviewer"]
    token = (tmp_path / "lab-runner.token").read_text().strip()
    assert daemon.tokens[token] == daemon.users["lab-runner"]["id"]
    assert (tmp_path / "lab-runner.token").stat().st_mode & 0o777 == 0o600
    assert tmp_path.stat().st_mode & 0o777 == 0o750
    assert not list(tmp_path.glob("*.tmp"))
    assert said == [
        "made the user lab-runner (operator, every environment)",
        "made the user learner (operator, environment lab)",
        "made the user reviewer (approver, environment lab)",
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
    assert (tmp_path / "learner.token").stat().st_mode & 0o777 == 0o600
    # The reviewer verifies in Krönika: the labs get no token of reviewer.
    assert sorted(path.name for path in tmp_path.iterdir()) == [
        "lab-runner.token",
        "learner.token",
    ]
    assert daemon.users["reviewer"]["id"] not in daemon.tokens.values()


def test_a_second_start_keeps_the_token_and_the_passwords(tmp_path, daemon):
    provide(daemon, tmp_path)
    token = (tmp_path / "lab-runner.token").read_text()
    learner = (tmp_path / "learner.token").read_text()
    daemon.calls.clear()
    said = provide(daemon, tmp_path, {"learner": "another-password-1"})
    assert (tmp_path / "lab-runner.token").read_text() == token
    assert (tmp_path / "learner.token").read_text() == learner
    assert ("POST", "/api/tokens") not in daemon.calls
    assert len(daemon.tokens) == 2
    assert daemon.users["learner"]["password"] == PASSWORDS["learner"]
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


def test_a_token_the_daemon_no_longer_knows_is_replaced(tmp_path, daemon):
    (tmp_path / "lab-runner.token").write_text("kro_from_an_older_krönika_volume\n")
    provide(daemon, tmp_path)
    token = (tmp_path / "lab-runner.token").read_text().strip()
    assert token in daemon.tokens


def test_a_sign_in_user_with_no_password_is_not_made_and_setup_says_so(
    tmp_path, daemon
):
    said = provide(daemon, tmp_path, {"learner": PASSWORDS["learner"]})
    assert set(daemon.users) == {"lab-runner", "learner"}
    assert (
        "did not make the user reviewer: LAB_REVIEWER_PASSWORD is empty "
        "(make demo writes it to .env)" in said
    )
    assert (tmp_path / "lab-runner.token").is_file()


def test_with_no_user_learner_setup_writes_no_token_of_learner(tmp_path, daemon):
    said = provide(daemon, tmp_path, {"reviewer": PASSWORDS["reviewer"]})
    assert set(daemon.users) == {"lab-runner", "reviewer"}
    assert not (tmp_path / "learner.token").exists()
    assert said[-1] == "made the token of lab-runner for the labs"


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
    monkeypatch.setenv("LAB_LEARNER_PASSWORD", PASSWORDS["learner"])
    monkeypatch.setenv("LAB_REVIEWER_PASSWORD", PASSWORDS["reviewer"])
    lab_setup.main()
    out = capsys.readouterr().out
    assert "lab-setup: made the token of lab-runner for the labs" in out
    assert ADMIN not in out
    daemon.refuse[("GET", "/api/me")] = 500
    daemon.refuse[("POST", "/api/tokens")] = 403
    with pytest.raises(SystemExit) as stopped:
        lab_setup.main()
    assert stopped.value.code == 1
    assert "lab-setup: Krönika refused to mint the token" in capsys.readouterr().err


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
    monkeypatch.setenv("LAB_LEARNER_PASSWORD", PASSWORDS["learner"])
    monkeypatch.setenv("LAB_REVIEWER_PASSWORD", PASSWORDS["reviewer"])
    (tmp_path / "tokens").mkdir()
    monkeypatch.setenv("LAB_SLO_DIR", str(slo_folder(tmp_path / "slos")))
    lab_setup.main()
    lines = capsys.readouterr().out.splitlines()
    assert lines[-4] == (
        "lab-setup: saved the SLO lab-teaching-api-availability as a draft in "
        "environment lab"
    )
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
    monkeypatch.delenv("LAB_SLO_DIR", raising=False)
    lab_setup.main()
    assert capsys.readouterr().out.splitlines()[-1] == (
        "lab-setup: saved no SLO: LAB_SLO_DIR names no folder"
    )
    assert daemon.slos == {}


def set_up(daemon: Daemon, tmp_path: Path, passwords=PASSWORDS) -> list[str]:
    """What setup does at a start: the users and tokens, then the SLOs saved
    and activated."""
    tokens = tmp_path / "tokens"
    tokens.mkdir(exist_ok=True)
    folder = tmp_path / "slos"
    if not folder.exists():
        slo_folder(folder)
    said = provide(daemon, tokens, passwords)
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
    said = set_up(daemon, tmp_path, {"learner": PASSWORDS["learner"]})
    assert {state["status"] for state in daemon.states.values()} == {"draft"}
    assert said[-1] == (
        "did not activate the SLOs lab-checkout-availability, "
        "lab-orders-availability, lab-teaching-api-availability: there is no "
        "user reviewer (make demo writes LAB_REVIEWER_PASSWORD to .env)"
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
