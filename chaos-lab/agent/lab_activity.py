"""The lab's own calls to the teaching API: its health, its reset, and the
recovery sample the lab takes itself when a run ended without one.

The experiments measure with tumult-http sample; Tumult runs no program of
the lab."""

import json
import math
import statistics
import time
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener


class NoRedirect(HTTPRedirectHandler):
    """Never forward a control credential or request outside the configured target."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise HTTPError(newurl, code, "Target redirects are not allowed", headers, fp)


OPENER = build_opener(ProxyHandler({}), NoRedirect())
SAMPLE_COUNT = 8
SAMPLE_INTERVAL_S = 0.08
THRESHOLD_MS = 200
# The lease of a fault: the inject step of the experiment sends it.
FAULT_DURATION_S = 12


def request(
    target_url: str, path: str, token: str = "", payload: dict | None = None
) -> tuple[int, dict]:
    """Contact only the configured teaching target, bypassing ambient proxies."""
    body = json.dumps(payload).encode() if payload is not None else None
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = "Bearer " + token
    req = Request(target_url + path, data=body, headers=headers)
    try:
        with OPENER.open(req, timeout=2) as response:
            return response.status, json.loads(response.read(8192))
    except HTTPError as exc:
        return exc.code, json.loads(exc.read(8192))


def sample(target_url: str) -> dict:
    """Measure observed responses; connection failures count as errors."""
    samples = []
    for index in range(SAMPLE_COUNT):
        started = time.monotonic()
        try:
            status, body = request(target_url, "/work")
            detail = body.get("dependencies", {})
        except (URLError, TimeoutError, OSError, ValueError) as exc:
            status, detail = 0, {"error": type(exc).__name__}
        samples.append(
            {
                "status": status,
                "latency_ms": round((time.monotonic() - started) * 1000, 2),
                "dependencies": detail,
            }
        )
        if index < SAMPLE_COUNT - 1:
            time.sleep(SAMPLE_INTERVAL_S)
    latencies = sorted(item["latency_ms"] for item in samples)
    errors = sum(item["status"] < 200 or item["status"] >= 400 for item in samples)
    p95 = latencies[math.ceil(len(latencies) * 0.95) - 1]
    return {
        "requests": len(samples),
        "errors": errors,
        "error_rate": errors / len(samples),
        "p95_ms": p95,
        "mean_ms": round(statistics.mean(latencies), 2),
        "healthy": errors == 0 and p95 <= THRESHOLD_MS,
        "samples": samples,
    }
