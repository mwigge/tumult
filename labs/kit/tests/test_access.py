"""The access guard serves a browser on this machine and refuses the rest."""

import pytest
from fastapi import FastAPI, Request
from fastapi.testclient import TestClient
from starlette.requests import Request as StarletteRequest

from labkit.access import (
    SECURITY_HEADERS,
    Payload,
    install_local_boundary,
    refuse,
)
from labkit.sessions import SessionStore


class Note(Payload):
    text: str


def guarded_app(max_body: int = 64) -> FastAPI:
    app = FastAPI()
    install_local_boundary(app, SessionStore("guard_session"), max_body=max_body)

    @app.get("/api/page")
    async def page(request: Request):
        return {"session": request.state.session is not None}

    @app.post("/api/notes")
    async def notes(body: Note):
        return {"text": body.text}

    @app.delete("/api/notes")
    async def forget():
        return {"forgotten": True}

    return app


@pytest.fixture
def client():
    with TestClient(guarded_app(), base_url="http://localhost:8089") as client:
        yield client


def bare_request(method: str, headers: dict[str, str]) -> StarletteRequest:
    return StarletteRequest(
        {
            "type": "http",
            "method": method,
            "scheme": "http",
            "path": "/api/notes",
            "query_string": b"",
            "server": ("localhost", 8089),
            "headers": [(k.lower().encode(), v.encode()) for k, v in headers.items()],
        }
    )


@pytest.mark.parametrize("host", ["localhost:8089", "127.0.0.1:8089", "[::1]:8089"])
def test_loopback_host_names_are_served(host):
    assert refuse(bare_request("GET", {"host": host})) is None


@pytest.mark.parametrize("host", ["attacker.example", "", "[::1", "10.0.0.5:8089"])
def test_other_host_names_are_refused_to_stop_dns_rebinding(host):
    answer = refuse(bare_request("GET", {"host": host}))
    assert answer.status_code == 400
    assert b"Use localhost" in answer.body


@pytest.mark.parametrize(
    "headers,status",
    [
        ({"origin": "https://evil.example"}, 403),
        ({"origin": "http://127.0.0.1:8089"}, 403),
        ({"sec-fetch-site": "cross-site"}, 403),
        ({"content-length": "many"}, 400),
        ({"content-length": "-1"}, 413),
        ({"content-length": "65"}, 413),
        ({"content-type": "application/json"}, 411),
        ({"content-length": "2", "content-type": "text/plain"}, 415),
    ],
)
def test_unsafe_writes_are_refused_before_the_route(headers, status):
    request = bare_request("POST", {"host": "localhost:8089", **headers})
    assert refuse(request, max_body=64).status_code == status


def test_a_same_origin_json_write_and_a_bodyless_delete_are_allowed():
    write = {
        "host": "localhost:8089",
        "origin": "http://localhost:8089",
        "content-length": "2",
        "content-type": "application/json; charset=utf-8",
    }
    assert refuse(bare_request("POST", write)) is None
    assert refuse(bare_request("DELETE", {"host": "localhost:8089"})) is None


def test_every_answer_carries_the_security_headers(client):
    response = client.get("/api/page")
    assert response.json() == {"session": True}
    for name, value in SECURITY_HEADERS.items():
        assert response.headers[name] == value
    assert "unsafe-inline" not in response.headers["content-security-policy"]


def test_the_health_check_is_open_and_starts_no_session(client):
    response = client.get("/api/health")
    assert response.json() == {"status": "ok"}
    assert "set-cookie" not in response.headers


def test_a_foreign_host_is_refused_by_the_running_app(client):
    response = client.get("/api/page", headers={"Host": "attacker.example"})
    assert response.status_code == 400


def test_the_real_body_size_is_capped_whatever_the_header_says(client):
    client.get("/api/page")
    response = client.post(
        "/api/notes",
        content=b'{"text": "' + b"x" * 200 + b'"}',
        headers={"content-type": "application/json", "content-length": "10"},
    )
    assert response.status_code == 413


def test_validation_errors_never_echo_the_input(client):
    client.get("/api/page")
    secret = "sk-never-echo-this"
    response = client.post("/api/notes", json={"text": "x", "key": secret})
    assert response.status_code == 422
    assert secret not in response.text
    assert response.json() == {
        "detail": "Invalid request. Check the fields and try again."
    }


def test_a_write_from_the_lab_page_reaches_the_route(client):
    client.get("/api/page")
    assert client.post("/api/notes", json={"text": "hi"}).json() == {"text": "hi"}
    assert client.delete("/api/notes").json() == {"forgotten": True}
