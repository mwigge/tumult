"""Sessions live in memory only: one per browser, with an expiry and a cap."""

import pytest
from fastapi import FastAPI, Request
from fastapi.testclient import TestClient

from labkit.access import install_local_boundary
from labkit.sessions import MAX_SESSIONS, SESSION_TTL, Session, SessionStore

COOKIE = "kit_session"


def session_app(store: SessionStore) -> FastAPI:
    app = FastAPI()
    install_local_boundary(app, store)

    @app.get("/api/whoami")
    async def whoami(request: Request):
        return {"id": id(request.state.session)}

    @app.post("/api/touch")
    async def touch(request: Request):
        return {"id": id(request.state.session)}

    return app


@pytest.fixture
def store():
    return SessionStore(COOKIE)


@pytest.fixture
def client(store):
    with TestClient(session_app(store), base_url="http://localhost:8089") as client:
        yield client


def test_defaults_match_one_hour_and_a_small_cap(store):
    assert (store.ttl, store.capacity) == (SESSION_TTL, MAX_SESSIONS) == (3600, 128)
    assert Session().provider is None


def test_a_page_load_starts_a_private_session_cookie(client, store):
    response = client.get("/api/whoami")
    cookie = response.headers["set-cookie"].lower()
    assert cookie.startswith(COOKIE + "=")
    assert "httponly" in cookie
    assert "samesite=strict" in cookie
    assert "max-age=3600" in cookie
    assert "secure" not in cookie
    assert len(store) == 1


def test_the_same_browser_keeps_its_session(client):
    first = client.get("/api/whoami").json()["id"]
    second = client.get("/api/whoami")
    assert second.json()["id"] == first
    assert "set-cookie" not in second.headers
    assert client.post("/api/touch", json={}).json()["id"] == first


def test_a_write_without_a_session_is_refused(client, store):
    response = client.post("/api/touch", json={})
    assert response.status_code == 403
    assert response.json() == {"detail": "Open or reload the lab before continuing."}
    assert len(store) == 0


def test_an_expired_session_is_forgotten(client, store):
    client.get("/api/whoami")
    store.ttl = -1
    assert client.post("/api/touch", json={}).status_code == 403
    assert len(store) == 0


def test_the_cap_refuses_a_new_browser_but_keeps_the_others(client, store):
    store.capacity = 1
    client.get("/api/whoami")
    cookie = client.cookies.get(COOKIE)
    client.cookies.clear()
    response = client.get("/api/whoami")
    assert response.status_code == 503
    assert response.json() == {"detail": "Too many local sessions. Try again later."}
    client.cookies.set(COOKIE, cookie)
    assert client.get("/api/whoami").status_code == 200


def test_clear_forgets_every_session(client, store):
    client.get("/api/whoami")
    store.clear()
    assert len(store) == 0
    assert client.post("/api/touch", json={}).status_code == 403


def test_the_cookie_is_secure_over_https(store):
    with TestClient(session_app(store), base_url="https://localhost:8089") as client:
        assert "secure" in client.get("/api/whoami").headers["set-cookie"].lower()
