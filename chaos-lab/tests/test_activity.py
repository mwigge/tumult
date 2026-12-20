"""The lab's own calls to the teaching API, with a mocked network."""

import io
import json
from urllib.error import HTTPError, URLError

import pytest

from agent import lab_activity as activity


def test_sampling_counts_network_errors_and_failed_http(monkeypatch):
    replies = iter(
        [
            (200, {"dependencies": {"cache": "ok"}}),
            URLError("offline"),
            (503, {"dependencies": {"cache": "unavailable"}}),
        ]
    )

    def fetch(*args):
        result = next(replies)
        if isinstance(result, Exception):
            raise result
        return result

    monkeypatch.setattr(activity, "SAMPLE_COUNT", 3)
    monkeypatch.setattr(activity, "request", fetch)
    monkeypatch.setattr(activity.time, "sleep", lambda _: None)
    result = activity.sample("http://target:5000")
    assert result["requests"] == 3
    assert result["errors"] == 2
    assert result["error_rate"] == pytest.approx(2 / 3)
    assert result["healthy"] is False
    assert result["samples"][1]["status"] == 0
    assert result["samples"][1]["dependencies"] == {"error": "URLError"}


@pytest.mark.parametrize("status", [200, 503])
def test_http_boundary_parses_success_and_error_without_losing_status(
    monkeypatch, status
):
    body = b'{"status":"observed"}'

    class Response(io.BytesIO):
        pass

    response = Response(body)
    response.status = status

    def open_request(request, timeout):
        assert request.full_url == "http://target:5000/fault"
        assert request.get_header("Authorization") == "Bearer private"
        assert json.loads(request.data) == {"fault": "latency"}
        assert timeout == 2
        if status == 503:
            raise HTTPError(request.full_url, status, "Unavailable", {}, response)
        return response

    monkeypatch.setattr(activity.OPENER, "open", open_request)
    assert activity.request(
        "http://target:5000", "/fault", "private", {"fault": "latency"}
    ) == (status, {"status": "observed"})
