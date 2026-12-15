"""lab-setup makes the users of the learn labs in Krönika and the token of the labs,
and saves the SLO of each lab target there as a draft.

The daemon here is a small HTTP server on 127.0.0.1 that keeps users,
tokens and SLOs as tumultd does, for the routes setup calls.
"""

import json
import os
import re
import shutil
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest
import yaml

import lab_setup

ADMIN = "kro_demo_seed_admin_token_for_the_tests"
PASSWORDS = {"learner": "learner-first-password", "reviewer": "reviewer-first-pw"}
OWNER = (os.getuid(), os.getgid())
USER_PATH = re.compile(r"^/api/users/([^/]+)/(role|scopes)$")
REPO = Path(__file__).resolve().parents[3]
# The one SLO file of each lab target, by the name compose mounts it under.
LAB_SLOS = {
    "checkout.slo.yaml": REPO / "perf-lab/perflab/slos/checkout.slo.yaml",
    "orders.slo.yaml": REPO / "dr-lab/drlab/slos/orders.slo.yaml",
    "teaching-api.slo.yaml": REPO / "chaos-lab/agent/slos/teaching-api.slo.yaml",
}


class Daemon:
    """tumultd as setup sees it: users, their roles and scopes, tokens and
    SLOs."""

    def __init__(self) -> None:
        self.users: dict[str, dict] = {}
        self.tokens: dict[str, str] = {}
        self.slos: dict[str, dict] = {}
        self.calls: list[tuple[str, str]] = []
        self.refuse: dict[tuple[str, str], int] = {}
        self.redirect: str | None = None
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
        if bearer != ADMIN:
            return 401, {"error": "unauthorized"}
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
            token = f"kro_{body['name']}_{len(self.tokens):04d}_minted_by_test"
            self.tokens[token] = body["user_id"]
            return 201, {"token": token}
        if (method, path) == ("POST", "/api/slos"):
            # A save that changes nothing adds no version: 200, not 201.
            added = self.slos.get(body["id"]) != body
            self.slos[body["id"]] = body
            return (201 if added else 200), {"id": body["id"], "added": added}
        matched = USER_PATH.match(path)
        user = self.by_id(matched[1]) if matched else None
        if user is None:
            return 404, {"error": "unknown user"}
        if matched[2] == "role":
            user["role"] = body["role"]
        else:
            user["env_scopes"] = body["environments"]
        return 200, {"ok": True}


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


def test_main_saves_the_slos_of_its_folder_after_the_users(
    tmp_path, daemon, monkeypatch, capsys
):
    monkeypatch.setattr(lab_setup, "LAB_OWNER", OWNER)
    monkeypatch.setattr(lab_setup, "DIRECTORY_OWNER", OWNER)
    monkeypatch.setenv("KRONIKA_URL", daemon.url)
    monkeypatch.setenv("KRONIKA_ADMIN_TOKEN", ADMIN)
    monkeypatch.setenv("LAB_TOKEN_DIR", str(tmp_path / "tokens"))
    (tmp_path / "tokens").mkdir()
    monkeypatch.setenv("LAB_SLO_DIR", str(slo_folder(tmp_path / "slos")))
    lab_setup.main()
    lines = capsys.readouterr().out.splitlines()
    assert lines[-1] == (
        "lab-setup: saved the SLO lab-teaching-api-availability as a draft in "
        "environment lab"
    )
    assert len(daemon.slos) == 3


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
