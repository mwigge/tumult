#!/usr/bin/env python3
"""Checks of docker/dynatrace-stand-in/server.py, the small server of the demo
that stands in for Dynatrace. It is ours, so these checks say what the demo
shows and not what Dynatrace does. That `tumultd` reads it is checked with a
real daemon in web/live-tests/dynatrace-stand-in.spec.ts."""

import importlib.util
import json
import re
import threading
import unittest
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "docker/dynatrace-stand-in/server.py"
QUESTIONS = "/platform/storage/query/v1/query:execute"
EVENTS = "/api/v2/events/ingest"
WINDOW = 'from:"2026-12-28T04:00:00.000Z", to:"2026-12-28T06:00:00.000Z"'


def load():
    spec = importlib.util.spec_from_file_location("stand_in", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


stand_in = load()


class StandInTests(unittest.TestCase):
    def setUp(self):
        self.server = stand_in.StandIn(("127.0.0.1", 0))
        self.base = f"http://127.0.0.1:{self.server.server_address[1]}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def ask(self, path, body=None, token=None):
        """The status and the text of the answer to `path`."""
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(self.base + path, data=data)
        if token:
            request.add_header("Authorization", token)
        try:
            with urllib.request.urlopen(request, timeout=10) as answer:
                return answer.status, answer.read().decode()
        except urllib.error.HTTPError as error:
            with error:
                return error.code, error.read().decode()

    def records(self, question):
        body = {"query": question, "maxResultRecords": 9}
        status, text = self.ask(QUESTIONS, body, f"Bearer {stand_in.READ_TOKEN}")
        self.assertEqual(status, 200, text)
        answer = json.loads(text)
        self.assertEqual(answer["state"], "SUCCEEDED")
        self.assertEqual(answer["result"]["metadata"]["grail"]["notifications"], [])
        return answer["result"]["records"]

    def send(self, event, token=None):
        token = token or f"Api-Token {stand_in.EVENTS_TOKEN}"
        status, text = self.ask(EVENTS, event, token)
        return status, json.loads(text)

    def test_the_page_says_that_it_is_a_stand_in_and_has_nothing_of_the_vendor(self):
        status, page = self.ask("/")

        self.assertEqual(status, 200)
        self.assertIn("<title>dynatrace-stand-in</title>", page)
        self.assertIn("This is not Dynatrace", page)
        self.assertIn("No event yet", page)
        # No picture, script, style or link of anybody else.
        self.assertNotRegex(page, r"<(img|script|link|svg)|https?://")

    def test_a_question_needs_the_token_to_read_and_an_event_the_one_for_events(self):
        for path, token in (
            (QUESTIONS, None),
            (QUESTIONS, f"Bearer {stand_in.EVENTS_TOKEN}"),
            (EVENTS, f"Api-Token {stand_in.READ_TOKEN}"),
            (EVENTS, f"Bearer {stand_in.EVENTS_TOKEN}"),
        ):
            with self.subTest(path=path, token=token):
                self.assertEqual(self.ask(path, {}, token)[0], 401)

    def test_the_topology_is_the_one_of_the_demo(self):
        nodes = self.records(f'smartscapeNodes "*", {WINDOW}\n| fields id, name')
        names = {node["id"]: node["name"] for node in nodes}
        edges = self.records(f'smartscapeEdges "calls", {WINDOW}')
        calls = {(names[e["source_id"]], names[e["target_id"]]) for e in edges}
        self.assertEqual(
            calls, {("demo-traffic", "demo-app"), ("demo-app", "demo-postgres")}
        )
        services = self.records(f'smartscapeNodes "SERVICE", {WINDOW}')
        self.assertEqual(
            sorted(service["name"] for service in services),
            ["demo-app", "demo-traffic"],
        )

    def test_the_open_problem_keeps_its_id_and_its_name_says_where_it_is_from(self):
        question = f"fetch dt.davis.problems, {WINDOW}"
        first = self.records(question)

        self.assertEqual(self.records(question), first)
        [problem] = first
        self.assertIn("dynatrace-stand-in", problem["event.name"])
        self.assertRegex(problem["event.start"], r"^\d{4}-\d\d-\d\dT[\d:.]+Z$")

    def test_a_series_has_a_value_for_each_step_of_the_window(self):
        question = (
            f"timeseries {{requests = x, p99 = y}}, {WINDOW}\n| filter "
            'toString(dt.smartscape.service) == "SERVICE-DEMOAPP"'
        )

        [record] = self.records(question)

        self.assertEqual(record["dt.smartscape.service"], "SERVICE-DEMOAPP")
        self.assertEqual(record["interval"], "300000000000")
        self.assertEqual(record["timeframe"]["start"], "2026-12-28T04:00:00.000Z")
        self.assertEqual((len(record["requests"]), len(record["p99"])), (24, 24))
        self.assertEqual(self.records(question.replace("DEMOAPP", "0")), [])

    def test_an_event_is_shown_as_text_and_the_last_hundred_are_kept(self):
        event = {
            "eventType": "CUSTOM_INFO",
            "title": "Tumult: <b>stop</b>, completed",
            "startTime": 1798434000000,
            "endTime": 1798434090250,
            "properties": {"tumult.run.id": "run-1", "tumult.target": "demo-app"},
        }

        status, answer = self.send(event)

        self.assertEqual(status, 201)
        self.assertEqual(answer["eventIngestResults"][0]["status"], "OK")
        page = self.ask("/")[1]
        self.assertIn("Tumult: &lt;b&gt;stop&lt;/b&gt;, completed", page)
        self.assertIn("run-1", page)
        self.assertNotIn("No event yet", page)
        for number in range(100):
            self.send({**event, "title": f"number {number}"})
        self.assertEqual(len(re.findall("<tr>", self.ask("/")[1])), 100)
        self.assertNotIn("stop", self.ask("/")[1])

    def test_an_event_on_a_service_it_does_not_have_is_kept_by_nobody(self):
        event = {"eventType": "CUSTOM_INFO", "title": "x"}
        for name, results in (("demo-app", 1), ("another", 0)):
            selector = f'type(SERVICE),entityName.equals("{name}")'
            status, answer = self.send({**event, "entitySelector": selector})
            with self.subTest(name=name):
                self.assertEqual(status, 201)
                self.assertEqual(len(answer["eventIngestResults"]), results)
        self.assertEqual(len(self.server.events), 1)

    def test_what_is_no_event_or_no_known_question_is_refused(self):
        token = f"Bearer {stand_in.READ_TOKEN}"
        self.assertEqual(self.send({})[0], 400)
        self.assertEqual(self.send({"eventType": "ERROR_EVENT", "title": "x"})[0], 400)
        self.assertEqual(self.send(["x"])[0], 400)
        self.assertEqual(self.ask(QUESTIONS, {"query": "fetch logs"}, token)[0], 400)
        self.assertEqual(self.ask(QUESTIONS, {}, token)[0], 400)
        self.assertEqual(self.ask("/nothing")[0], 404)
        self.assertEqual(self.ask("/nothing", {})[0], 404)
        large = {"eventType": "CUSTOM_INFO", "title": "x" * stand_in.MOST_BYTES}
        self.assertEqual(self.send(large)[0], 413)


if __name__ == "__main__":
    unittest.main()
