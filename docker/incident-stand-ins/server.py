#!/usr/bin/env python3
"""incident-stand-ins: a small server of our own for the demo of Tumult.

This is not PagerDuty and not incident.io. It answers the few questions that
Tumult asks each of them, with incidents that we made up about the demo. So
the demo shows what Tumult does with an incident tool, with no account and no
cost. It proves nothing about the two services.

It is off by default. `COMPOSE_PROFILES=incident-stand-ins make demo` starts
it, and its page at / lists the incidents.
"""

import html
import json
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit

# LOCAL TESTING ONLY: the keys of the stand-ins, known to everyone. They open
# nothing but this server. docker/signoz/with-connectors.sh gives them to
# tumultd.
PAGERDUTY_KEY = "pagerduty-stand-in-read-only"
INCIDENT_IO_KEY = "incident-io-stand-in-viewer"

DOCUMENT = "STANDINDOC1"


def as_text(at):
    return at.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def pagerduty_incidents(start):
    """One incident that is open since the start, and one that is over."""
    person = {"id": "PSTANDP", "type": "user_reference", "summary": "Sam Stand-In"}
    began, ended = start - timedelta(hours=26), start - timedelta(hours=25)
    return [
        {
            "id": f"PSTANDIN{int(start.timestamp())}",
            "title": "demo-postgres is down, made up by pagerduty-stand-in",
            "status": "triggered",
            "urgency": "high",
            "created_at": as_text(start),
            "updated_at": as_text(start),
            "resolved_at": None,
            "service": {"type": "service_reference", "summary": "demo-postgres"},
            "assignments": [{"at": as_text(start), "assignee": person}],
            "acknowledgements": [],
        },
        {
            "id": "PSTANDINOVER",
            "title": "demo-app is slow, made up by pagerduty-stand-in",
            "status": "resolved",
            "urgency": "low",
            "created_at": as_text(began),
            "updated_at": as_text(ended),
            "resolved_at": as_text(ended),
            "last_status_change_by": person,
            "service": {"type": "service_reference", "summary": "demo-app"},
            "assignments": [],
            "acknowledgements": [],
        },
    ]


REVIEW = {
    "sections": [
        {
            "title": "What happened",
            "content": "Made up by pagerduty-stand-in: the demo app answered slowly.",
        },
        {
            "title": "Root causes",
            "content": "Sam Stand-In found a lock on the table of orders.",
        },
    ]
}


def incident_io_incidents(start):
    """One incident that is over, with a post-mortem."""
    began, ended = start - timedelta(hours=50), start - timedelta(hours=49)
    named = {"id": "STANDINT", "name": "Resolved at", "rank": 1}
    field = {"id": "STANDINF", "name": "Affected services", "options": []}
    return [
        {
            "id": "STANDIN1",
            "reference": "INC-1",
            "name": "demo-postgres has too many connections, made up by "
            "incident-io-stand-in",
            "visibility": "public",
            "mode": "standard",
            "created_at": as_text(began),
            "updated_at": as_text(ended),
            "creator": {"user": {"id": "STANDINU", "name": "Sam Stand-In"}},
            "incident_role_assignments": [],
            "incident_status": {"name": "Closed", "category": "closed"},
            "severity": {"name": "Major"},
            "custom_field_entries": [
                {
                    "custom_field": field,
                    "values": [{"value_option": {"value": "demo-postgres"}}],
                }
            ],
            "incident_timestamp_values": [
                {"incident_timestamp": named, "value": {"value": as_text(ended)}}
            ],
            "postmortem_document_ids": [DOCUMENT],
        }
    ]


MARKDOWN = """# INC-1

Made up by incident-io-stand-in.

## Cause

A batch job opened a connection for each row.
So demo-postgres had too many connections. Sam Stand-In stopped the job.
"""


class StandIns(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address):
        super().__init__(address, Handler)
        start = datetime.now(timezone.utc)
        self.pagerduty = pagerduty_incidents(start)
        self.incident_io = incident_io_incidents(start)


def of_pagerduty(server, path, query):
    """The answer of the stand-in for PagerDuty, or None for no such page."""
    over = server.pagerduty[1]
    if path == "/incidents":
        statuses = query.get("statuses[]")
        found = [
            one
            for one in server.pagerduty
            if statuses is None or one["status"] in statuses
        ]
        return {"incidents": found, "limit": 100, "offset": 0, "more": False}
    if path == "/incidents/reviews":
        return {"incident_reviews": [], "more": False}
    if path == f"/incidents/{over['id']}/review":
        return {"incident_review": {**REVIEW, "incident_id": over["id"]}}
    return None


def of_incident_io(server, path):
    """The answer of the stand-in for incident.io, or None for no such page."""
    documents = "/v1/postmortem_documents"
    person = {"id": "STANDINU", "name": "Sam Stand-In"}
    return {
        "/v1/identity": {
            "identity": {"name": "incident-io-stand-in", "roles": ["viewer"]}
        },
        "/v2/incidents": {
            "incidents": server.incident_io,
            "pagination_meta": {"page_size": 100},
        },
        documents: {"postmortem_documents": [], "pagination_meta": {"page_size": 1}},
        f"{documents}/{DOCUMENT}": {
            "postmortem_document": {"id": DOCUMENT, "editors": [person]}
        },
        f"{documents}/{DOCUMENT}/content": {"markdown": MARKDOWN},
    }.get(path)


def page(server):
    titles = [one["title"] for one in server.pagerduty]
    titles += [one["name"] for one in server.incident_io]
    rows = "".join(f"<li>{html.escape(title)}</li>" for title in titles)
    return f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>incident-stand-ins</title></head>
<body><h1>incident-stand-ins</h1>
<p><strong>This is not PagerDuty and not incident.io.</strong> It is a small server of
the Tumult demo. Its incidents are made up.</p>
<ul>{rows}</ul></body></html>"""


class Handler(BaseHTTPRequestHandler):
    timeout = 10

    def do_GET(self):
        asked = urlsplit(self.path)
        if asked.path == "/health":
            return self.say(200, {"status": "ok"})
        if asked.path == "/":
            return self.send(200, "text/html; charset=utf-8", page(self.server))
        key = self.headers.get("Authorization")
        if asked.path.startswith("/incidents"):
            if key != f"Token token={PAGERDUTY_KEY}":
                return self.say(401, {})
            query = parse_qs(asked.query)
            return self.found(of_pagerduty(self.server, asked.path, query))
        if key != f"Bearer {INCIDENT_IO_KEY}":
            return self.say(401, {})
        return self.found(of_incident_io(self.server, asked.path))

    def found(self, answer):
        if answer is None:
            return self.say(404, {})
        return self.say(200, answer)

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
    StandIns(("0.0.0.0", 8080)).serve_forever()  # nosec B104
