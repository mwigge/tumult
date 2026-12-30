#!/usr/bin/env python3
"""Checks of docker/incident-stand-ins/server.py, the small server of the demo
that stands in for PagerDuty and incident.io. It is ours, so these checks say
what the demo shows and not what the two services do. That `tumultd` reads it
is checked with a real daemon in web/live-tests/tool-incidents.spec.ts."""

import importlib.util
import json
import threading
import unittest
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "docker/incident-stand-ins/server.py"


def load():
    spec = importlib.util.spec_from_file_location("stand_ins", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


stand_ins = load()
PAGERDUTY = f"Token token={stand_ins.PAGERDUTY_KEY}"
INCIDENT_IO = f"Bearer {stand_ins.INCIDENT_IO_KEY}"


class StandInsTests(unittest.TestCase):
    def setUp(self):
        self.server = stand_ins.StandIns(("127.0.0.1", 0))
        self.base = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def ask(self, path, key=None):
        """The status and the text of the answer to `path`."""
        request = urllib.request.Request(self.base + path)
        if key:
            request.add_header("Authorization", key)
        try:
            with urllib.request.urlopen(request, timeout=10) as answer:
                return answer.status, answer.read().decode()
        except urllib.error.HTTPError as error:
            with error:
                return error.code, error.read().decode()

    def read(self, path, key):
        status, text = self.ask(path, key)
        self.assertEqual(status, 200, text)
        return json.loads(text)

    def test_the_page_says_that_it_is_a_stand_in_and_has_nothing_of_a_vendor(self):
        status, page = self.ask("/")
        self.assertEqual(status, 200)
        self.assertIn("This is not PagerDuty and not incident.io", page)
        self.assertNotRegex(page, r"<(img|script|link|svg)|https?://")
        self.assertEqual(self.ask("/health")[0], 200)

    def test_each_tool_takes_its_own_key_only(self):
        for path, key in (
            ("/incidents", None),
            ("/incidents", INCIDENT_IO),
            ("/v2/incidents", PAGERDUTY),
            ("/v1/identity", None),
        ):
            with self.subTest(path=path, key=key):
                self.assertEqual(self.ask(path, key)[0], 401)
        self.assertEqual(self.ask("/incidents/x/review", PAGERDUTY)[0], 404)
        self.assertEqual(self.ask("/v2/x", INCIDENT_IO)[0], 404)

    def test_every_title_says_which_stand_in_made_it_up(self):
        for one in self.read("/incidents", PAGERDUTY)["incidents"]:
            self.assertIn("made up by pagerduty-stand-in", one["title"])
        for one in self.read("/v2/incidents", INCIDENT_IO)["incidents"]:
            self.assertIn("made up by incident-io-stand-in", one["name"])

    def test_the_open_and_the_ended_incidents_are_asked_for_apart(self):
        def ids(query):
            answer = self.read(f"/incidents?{query}", PAGERDUTY)
            return [one["id"] for one in answer["incidents"]]

        [first] = ids("statuses%5B%5D=triggered&statuses%5B%5D=acknowledged")
        self.assertTrue(first.startswith("PSTANDIN"))
        self.assertEqual(ids("statuses%5B%5D=resolved"), ["PSTANDINOVER"])

    def test_an_incident_that_is_over_has_a_post_mortem(self):
        review = self.read("/incidents/PSTANDINOVER/review", PAGERDUTY)
        self.assertEqual(len(review["incident_review"]["sections"]), 2)
        [one] = self.read("/v2/incidents", INCIDENT_IO)["incidents"]
        [document] = one["postmortem_document_ids"]
        path = f"/v1/postmortem_documents/{document}"
        self.assertIn("postmortem_document", self.read(path, INCIDENT_IO))
        text = self.read(f"{path}/content", INCIDENT_IO)["markdown"]
        cause = text.split("## Cause")[1]
        # Words that Tumult knows, so its page can propose what went wrong.
        self.assertIn("too many connections", cause)


if __name__ == "__main__":
    unittest.main()
