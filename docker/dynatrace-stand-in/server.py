#!/usr/bin/env python3
"""dynatrace-stand-in: a small server of our own for the demo of Tumult.

This is not Dynatrace. It answers the few questions that Tumult asks a
Dynatrace, with values that we made up about the demo, and it keeps the
events that Tumult sends. So the demo shows what Tumult does with a
Dynatrace, with no account and no cost. It proves nothing about Dynatrace.

It is off by default. `COMPOSE_PROFILES=dynatrace-stand-in make demo` starts
it, and its page at / shows the events it got.
"""

import html
import json
import math
import re
import threading
from collections import deque
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# LOCAL TESTING ONLY: the tokens of the stand-in, known to everyone. They open
# nothing but this server. docker/signoz/with-connectors.sh gives them to
# tumultd.
READ_TOKEN = "dt0s16.STANDIN.read-only-for-the-demo"
EVENTS_TOKEN = "dt0c01.STANDIN.events-only-for-the-demo"

QUESTIONS = "/platform/storage/query/v1/query:execute"
EVENTS = "/api/v2/events/ingest"
MOST_BYTES = 64 * 1024
MOST_EVENTS = 100
STEP = timedelta(minutes=5)

SERVICES = [
    {"id": "SERVICE-DEMOAPP", "name": "demo-app"},
    {"id": "SERVICE-DEMOTRAFFIC", "name": "demo-traffic"},
]
DATABASES = [{"id": "DB_DATABASE_POSTGRESQL-DEMO", "name": "demo-postgres"}]
CALLS = [
    {
        "source_id": "SERVICE-DEMOTRAFFIC",
        "target_id": "SERVICE-DEMOAPP",
        "target_type": "SERVICE",
    },
    {
        "source_id": "SERVICE-DEMOAPP",
        "target_id": "DB_DATABASE_POSTGRESQL-DEMO",
        "target_type": "DB_DATABASE_POSTGRESQL",
    },
]


def as_text(at):
    return at.astimezone(timezone.utc).isoformat(timespec="milliseconds")[:-6] + "Z"


def problem_since(start):
    """The one open problem. It is a new one after each start."""
    return {
        "event.id": f"stand-in-{int(start.timestamp())}",
        "display_id": "S-1",
        "event.name": "Slow answers, made up by dynatrace-stand-in",
        "event.category": "SLOWDOWN",
        "event.start": as_text(start),
        "maintenance.is_under_maintenance": False,
        "root_cause.smartscape_entity": "SERVICE-DEMOAPP",
        "smartscape.affected_entities": ["SERVICE-DEMOAPP"],
    }


def series(question):
    """A wave of requests and of times for each service that is asked for."""
    window = re.search(r'from:"([^"]+)", to:"([^"]+)"', question)
    if not window:
        return []
    start, end = (datetime.fromisoformat(at) for at in window.groups())
    steps = max(0, min(300, (end - start) // STEP))
    waves = [math.sin((start.timestamp() + n * 300) / 3600) for n in range(steps)]
    return [
        {
            "dt.smartscape.service": service["id"],
            "timeframe": {"start": as_text(start), "end": as_text(end)},
            "interval": str(STEP // timedelta(microseconds=1) * 1000),
            "requests": [round(5 + wave, 3) for wave in waves],
            # Microseconds.
            "p99": [round(20_000 + 4_000 * wave, 1) for wave in waves],
        }
        for service in SERVICES
        if f'"{service["id"]}"' in question
    ]


def records(question, problem):
    """The records for `question`, or None for one that it does not know."""
    if question.startswith('smartscapeNodes "SERVICE"'):
        return SERVICES
    if question.startswith('smartscapeNodes "*"'):
        return SERVICES + DATABASES
    if question.startswith('smartscapeEdges "calls"'):
        return CALLS
    if question.startswith("fetch dt.davis.problems"):
        return [problem]
    if question.startswith("timeseries"):
        return series(question)
    return None


def hits(event):
    """How many things of the stand-in the event is on: the whole
    environment is one."""
    selector = event.get("entitySelector")
    if selector is None:
        return 1
    return sum(f'entityName.equals("{s["name"]}")' in str(selector) for s in SERVICES)


def page(events):
    def cell(value):
        return f"<td>{html.escape(str(value))}</td>"

    rows = "".join(
        "<tr>"
        + cell(event["title"])
        + cell(event.get("entitySelector", "the whole environment"))
        + cell(json.dumps(event.get("properties", {})))
        + "</tr>"
        for event in events
    )
    shown = f"<table>{rows}</table>" if rows else "<p>No event yet.</p>"
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>dynatrace-stand-in</title></head>
<body><h1>dynatrace-stand-in</h1>
<p><strong>This is not Dynatrace.</strong> It is a small server of the Tumult demo.
Its services, its problem and its numbers are made up.</p>
<h2>Events that Tumult sent, the newest first</h2>
{shown}</body></html>"""


class StandIn(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address):
        super().__init__(address, Handler)
        self.problem = problem_since(datetime.now(timezone.utc))
        self.events = deque(maxlen=MOST_EVENTS)
        self.lock = threading.Lock()


class Handler(BaseHTTPRequestHandler):
    timeout = 10

    def do_GET(self):
        if self.path == "/health":
            return self.say(200, {"status": "ok"})
        if self.path != "/":
            return self.say(404, {})
        with self.server.lock:
            events = list(self.server.events)
        return self.send(200, "text/html; charset=utf-8", page(events))

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        if length > MOST_BYTES:
            self.close_connection = True
            return self.say(413, {})
        body = self.rfile.read(length)
        token = {
            QUESTIONS: f"Bearer {READ_TOKEN}",
            EVENTS: f"Api-Token {EVENTS_TOKEN}",
        }.get(self.path)
        if token is None:
            return self.say(404, {})
        if self.headers.get("Authorization") != token:
            return self.say(401, {})
        try:
            given = json.loads(body)
        except ValueError:
            return self.say(400, {})
        if not isinstance(given, dict):
            return self.say(400, {})
        if self.path == QUESTIONS:
            return self.answer(given)
        return self.keep(given)

    def answer(self, given):
        found = records(str(given.get("query")), self.server.problem)
        if found is None:
            return self.say(400, {})
        metadata = {"grail": {"scannedBytes": 0, "notifications": []}}
        result = {"records": found, "types": [], "metadata": metadata}
        return self.say(200, {"state": "SUCCEEDED", "progress": 100, "result": result})

    def keep(self, event):
        # It takes the one type that opens no problem.
        if event.get("eventType") != "CUSTOM_INFO" or not event.get("title"):
            return self.say(400, {})
        count = hits(event)
        if count:
            with self.server.lock:
                self.server.events.appendleft(event)
        results = [{"correlationId": "stand-in", "status": "OK"}] * count
        return self.say(201, {"reportCount": count, "eventIngestResults": results})

    def say(self, status, body):
        self.send(status, "application/json", json.dumps(body))

    def send(self, status, kind, text):
        data = text.encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        """No line for each request: Tumult asks each minute."""


if __name__ == "__main__":
    # In a container of its own: compose publishes it on 127.0.0.1 only.
    StandIn(("0.0.0.0", 8080)).serve_forever()  # nosec B104
