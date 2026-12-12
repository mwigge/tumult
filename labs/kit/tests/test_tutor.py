"""The tutor hook: each lab brings its prompt and context; the model never acts."""

import asyncio
import json

import httpx
import pytest
from conftest import PROMPT, DemoLab, make_app
from fastapi.testclient import TestClient

from labkit import tutor
from labkit.tutor import DEFAULT_MODELS, ProviderConfig, ProviderError, ask_provider

ANSWERS = {
    "openai": {"output": [{"content": [{"type": "output_text", "text": "Measured."}]}]},
    "anthropic": {"content": [{"type": "text", "text": "Measured."}]},
    "ollama": {"message": {"content": "Measured."}},
}


def ask(config, response, *, question="Why?", context=None, prompt=PROMPT):
    seen = []

    def handle(request):
        seen.append(request)
        if isinstance(response, Exception):
            raise response
        return response

    async def run():
        transport = httpx.MockTransport(handle)
        async with httpx.AsyncClient(transport=transport) as client:
            return await ask_provider(
                config,
                question,
                context or {"p95_ms": 410},
                prompt=prompt,
                client=client,
            )

    return asyncio.run(run()), seen


@pytest.mark.parametrize("provider", ["openai", "anthropic", "claude", "ollama"])
def test_the_lab_prompt_and_context_reach_every_provider(provider, monkeypatch):
    monkeypatch.delenv("OLLAMA_BASE_URL", raising=False)
    name = "anthropic" if provider == "claude" else provider
    answer, seen = ask(
        ProviderConfig(provider, "model", "secret-key"),
        httpx.Response(200, json=ANSWERS[name]),
    )
    assert answer == "Measured."
    body = json.loads(seen[0].content)
    system = {
        "openai": body.get("instructions"),
        "anthropic": body.get("system"),
        "ollama": body["messages"][0]["content"] if "messages" in body else None,
    }[name]
    assert system == PROMPT
    assert "410" in seen[0].content.decode()
    assert "tools" not in body
    assert "secret-key" not in seen[0].content.decode()


def test_a_local_ollama_needs_no_key_and_sends_none(monkeypatch):
    monkeypatch.setenv("OLLAMA_BASE_URL", "http://127.0.0.1:11434")
    _, seen = ask(
        ProviderConfig("ollama", DEFAULT_MODELS["ollama"]),
        httpx.Response(200, json=ANSWERS["ollama"]),
    )
    assert str(seen[0].url) == "http://127.0.0.1:11434/api/chat"
    assert "authorization" not in seen[0].headers


def test_cloud_ollama_needs_a_key_and_uses_it(monkeypatch):
    monkeypatch.setenv("OLLAMA_BASE_URL", "https://ollama.com")
    with pytest.raises(ProviderError, match="key"):
        ask(ProviderConfig("ollama", "model"), httpx.Response(200, json={}))
    _, seen = ask(
        ProviderConfig("ollama", "model", "cloud-key"),
        httpx.Response(200, json=ANSWERS["ollama"]),
    )
    assert str(seen[0].url) == "https://ollama.com/api/chat"
    assert seen[0].headers["authorization"] == "Bearer cloud-key"


@pytest.mark.parametrize(
    "url",
    [
        "https://user:secret@ollama.com",
        "http://ollama.com",
        "https://evil.example",
        "http://localhost:11434/api",
        "http://localhost:11434?key=secret",
        "http://169.254.169.254",
        "http://127.0.0.1:bad",
    ],
)
def test_an_unsafe_ollama_address_is_refused(url, monkeypatch):
    monkeypatch.setenv("OLLAMA_BASE_URL", url)
    with pytest.raises(ProviderError, match="Ollama"):
        ask(ProviderConfig("ollama", "model", "key"), httpx.Response(200, json={}))


@pytest.mark.parametrize(
    "config,question,context",
    [
        (ProviderConfig("bad", "model", "key"), "Why?", {}),
        (ProviderConfig("openai", "bad\nmodel", "key"), "Why?", {}),
        (ProviderConfig("openai", "model", "bad key"), "Why?", {}),
        (ProviderConfig("openai", "model"), "Why?", {}),
        (ProviderConfig("openai", "model", "key"), " ", {}),
        (ProviderConfig("openai", "model", "key"), "Why?", {"x": "y" * 48001}),
        (ProviderConfig("openai", "model", "key"), "Why?", {"x": float("nan")}),
    ],
)
def test_bad_input_fails_before_any_request(config, question, context):
    with pytest.raises(ProviderError) as error:
        ask(config, httpx.Response(200, json={}), question=question, context=context)
    assert error.value.status_code == 400


@pytest.mark.parametrize(
    "response,status",
    [
        (httpx.Response(401, text="secret-key"), 400),
        (httpx.Response(429, text="secret-key"), 429),
        (httpx.Response(404, text="secret-key"), 400),
        (httpx.Response(503, text="secret-key"), 502),
        (httpx.Response(200, text="not json secret-key"), 502),
        (httpx.Response(200, json={"content": [{"type": "tool_use"}]}), 502),
        (httpx.Response(200, text="x" * 256001), 502),
        (httpx.ConnectError("secret-key"), 502),
        (httpx.ReadTimeout("secret-key"), 504),
    ],
)
def test_provider_failures_become_safe_messages(response, status):
    with pytest.raises(ProviderError) as error:
        ask(ProviderConfig("anthropic", "model", "secret-key"), response)
    assert error.value.status_code == status
    assert "secret-key" not in str(error.value)


def test_an_echoed_key_is_redacted():
    answer, _ = ask(
        ProviderConfig("anthropic", "model", "sk-private"),
        httpx.Response(200, json={"content": [{"type": "text", "text": "sk-private"}]}),
    )
    assert answer == "[redacted]"


def test_the_whole_request_has_a_deadline(monkeypatch):
    monkeypatch.setattr(tutor, "REQUEST_TIMEOUT_SECONDS", 0.02)

    async def stalled(_request):
        await asyncio.sleep(60)

    async def run():
        transport = httpx.MockTransport(stalled)
        async with httpx.AsyncClient(transport=transport) as client:
            await ask_provider(
                ProviderConfig("openai", "model", "key"),
                "Why?",
                {},
                prompt=PROMPT,
                client=client,
            )

    with pytest.raises(ProviderError, match="timed out") as error:
        asyncio.run(asyncio.wait_for(run(), 2))
    assert error.value.status_code == 504


@pytest.fixture
def provider_calls(monkeypatch):
    """Answer every provider call from memory and keep what was sent."""
    calls = []
    real = httpx.AsyncClient

    def handle(request):
        calls.append(json.loads(request.content))
        return httpx.Response(200, json=ANSWERS["anthropic"])

    def factory(**kwargs):
        assert kwargs == {"trust_env": False}
        return real(transport=httpx.MockTransport(handle))

    monkeypatch.setattr(httpx, "AsyncClient", factory)
    return calls


@pytest.fixture
def lab(tmp_path, fake_tumult):
    engine = DemoLab(tmp_path / "data", fake_tumult)
    with TestClient(
        make_app(engine, tmp_path / "web"), base_url="http://localhost:8089"
    ) as client:
        client.get("/api/status")
        yield client, engine


def connect(client):
    response = client.post(
        "/api/settings",
        json={"provider": "anthropic", "model": "claude-x", "api_key": "sk-private"},
    )
    assert response.status_code == 200
    return response


def test_settings_keep_the_key_in_the_session_and_never_return_it(lab):
    client, _ = lab
    saved = connect(client)
    assert saved.json()["configured"] is True
    assert "sk-private" not in saved.text
    assert "sk-private" not in client.get("/api/status").text
    assert client.delete("/api/settings").json()["configured"] is False


@pytest.mark.parametrize(
    "body",
    [
        {"provider": "openai", "model": "gpt-4.1-mini", "api_key": ""},
        {"provider": "openai", "model": "gpt-4.1-mini", "api_key": "bad\nkey"},
    ],
)
def test_a_missing_or_corrupt_key_is_refused(lab, body):
    client, _ = lab
    response = client.post("/api/settings", json=body)
    assert response.status_code == 400
    assert "bad\nkey" not in response.text


def test_asking_without_a_model_points_to_the_settings(lab):
    client, _ = lab
    response = client.post("/api/ask", json={"q": "Why?"})
    assert response.status_code == 409
    assert "Tutor settings" in response.json()["detail"]


def test_the_lab_context_and_the_selected_run_reach_the_model(lab, provider_calls):
    client, engine = lab
    connect(client)
    run = client.post("/api/runs", json={"scenario_id": "steady", "armed": True})
    answer = client.post(
        "/api/ask", json={"q": "What happened?", "run_id": run.json()["id"]}
    )
    assert answer.json() == {
        "answer": "Measured.",
        "provider": "anthropic",
        "model": "claude-x",
    }
    sent = provider_calls[0]
    assert sent["system"] == PROMPT
    context = sent["messages"][0]["content"]
    assert run.json()["id"] in context
    assert "Steady service" in context
    assert client.post("/api/ask", json={"q": "?", "run_id": "nope"}).status_code == 404


def test_an_empty_question_is_refused(lab):
    client, _ = lab
    connect(client)
    assert client.post("/api/ask", json={"q": "   "}).status_code == 400


def test_ten_questions_a_minute_per_session(lab, provider_calls):
    client, _ = lab
    connect(client)
    for _ in range(10):
        assert client.post("/api/ask", json={"q": "Why?"}).status_code == 200
    limited = client.post("/api/ask", json={"q": "Why?"})
    assert limited.status_code == 429
    assert len(provider_calls) == 10


def test_a_second_question_waits_for_the_first(lab):
    client, _ = lab
    connect(client)
    session = next(iter(client.app.state.sessions._sessions.values()))

    async def hold():
        await session.ask_lock.acquire()

    asyncio.run(hold())
    response = client.post("/api/ask", json={"q": "Why?"})
    assert response.status_code == 429
    assert response.json() == {"detail": "Wait for the current tutor response."}


def test_a_provider_error_reaches_the_learner_with_its_status(lab, monkeypatch):
    client, _ = lab
    connect(client)

    async def failing(*_args, **_kwargs):
        raise ProviderError("Provider temporarily unavailable.", 503)

    monkeypatch.setattr(tutor, "ask_provider", failing)
    response = client.post("/api/ask", json={"q": "Why?"})
    assert response.status_code == 503
    assert response.json() == {"detail": "Provider temporarily unavailable."}
