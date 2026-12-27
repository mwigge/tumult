"""In the demo stack a lab run goes to Krönika, and the lab checks it arrived.

The daemon here is a small HTTP server on 127.0.0.1 that answers as the
daemon does: `GET /api/experiments/<id>` is 200 for a run it holds.
"""

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest
from conftest import DemoLab

from labkit.kronika import (
    RESTART,
    Kronika,
    arrival,
    known_password,
    look_up,
    sending,
    slo_advice,
)

TOKEN = "kro_lab_runner_token_for_the_tests_0001"
RUN_ID = "0f6c1d2e-lab-run"
JOURNAL = (
    f"experiment_title: lab chaos latency\nexperiment_id: {RUN_ID}\nstatus: completed\n"
)
NOT_STORED = (
    "the run was not stored: daemon rejected journal import: HTTP 403 "
    "Forbidden: insufficient role. Its journal is at journal.toon"
)


class Daemon:
    """A stand-in for tumultd: the answer of each path, and each request seen."""

    def __init__(self) -> None:
        self.answers: dict[str, tuple[int, dict, dict]] = {}
        self.seen: list[tuple[str, str | None]] = []
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                daemon.seen.append((self.path, self.headers.get("Authorization")))
                status, body, headers = daemon.answers.get(
                    self.path, (404, {"error": "experiment not found"}, {})
                )
                data = json.dumps(body).encode()
                self.send_response(status)
                for name, value in headers.items():
                    self.send_header(name, value)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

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


@pytest.fixture
def daemon():
    stand_in = Daemon()
    yield stand_in
    stand_in.close()


def token_file(folder: Path, text: str = TOKEN + "\n") -> Path:
    path = folder / "lab-runner.token"
    path.write_text(text)
    return path


def kronika_at(url: str, folder: Path) -> Kronika:
    return Kronika(
        url=url,
        token_file=token_file(folder),
        public_url="http://localhost:14318",
        otlp_endpoint="http://tumult-collector:4317",
    )


def run_folder(folder: Path, journal: str | None = JOURNAL, log: str = "") -> Path:
    run = folder / "run"
    run.mkdir()
    if journal is not None:
        (run / "journal.toon").write_text(journal)
    (run / "tumult.log").write_text(log)
    return run


def check(kronika: Kronika, run: Path, refusal: str | None = None) -> dict:
    journal = run / "journal.toon"
    return arrival(
        kronika,
        journal if journal.is_file() else None,
        run / "tumult.log",
        refusal,
    )


def test_a_lab_with_no_daemon_keeps_its_runs_with_no_ingest():
    assert Kronika.from_env({}) is None
    assert Kronika.from_env({"LAB_DAEMON_URL": "  "}) is None
    # The setting of the CLI in a shell of a developer is not the lab's.
    assert Kronika.from_env({"TUMULT_DAEMON_URL": "http://localhost:4318"}) is None
    assert sending(None) == (["--no-ingest"], {}, None)


def test_the_stack_gives_the_lab_its_daemon_token_file_and_public_address(tmp_path):
    path = token_file(tmp_path)
    kronika = Kronika.from_env(
        {
            "LAB_DAEMON_URL": "http://tumultd:4318/",
            "LAB_DAEMON_TOKEN_FILE": str(path),
            "LAB_KRONIKA_URL": "http://localhost:24318/",
            "LAB_OTLP_ENDPOINT": "http://tumult-collector:4317",
        }
    )
    assert kronika == Kronika(
        url="http://tumultd:4318",
        token_file=path,
        public_url="http://localhost:24318",
        otlp_endpoint="http://tumult-collector:4317",
    )
    bare = Kronika.from_env(
        {"LAB_DAEMON_URL": "http://tumultd:4318", "LAB_DAEMON_TOKEN_FILE": "/t"}
    )
    assert bare is not None
    assert (bare.public_url, bare.otlp_endpoint) == ("http://tumultd:4318", None)


@pytest.mark.parametrize(
    "settings,reason",
    [
        ({"LAB_DAEMON_URL": "http://tumultd:4318"}, "LAB_DAEMON_TOKEN_FILE"),
        (
            {"LAB_DAEMON_URL": "file:///etc", "LAB_DAEMON_TOKEN_FILE": "/t"},
            "an http address",
        ),
        (
            {"LAB_DAEMON_URL": "tumultd:4318", "LAB_DAEMON_TOKEN_FILE": "/t"},
            "an http address",
        ),
    ],
)
def test_a_daemon_setting_the_lab_cannot_use_stops_the_lab(settings, reason):
    with pytest.raises(ValueError, match=reason):
        Kronika.from_env(settings)


def test_a_run_in_the_stack_sends_its_journal_and_traces_with_the_lab_token(
    tmp_path,
):
    sent = sending(kronika_at("http://tumultd:4318", tmp_path))
    assert sent.arguments == []
    assert sent.environment == {
        "TUMULT_DAEMON_URL": "http://tumultd:4318",
        "TUMULT_DAEMON_TOKEN": TOKEN,
        "OTEL_EXPORTER_OTLP_ENDPOINT": "http://tumult-collector:4317",
        "TUMULT_OTEL_ENABLED": "true",
    }
    assert sent.refusal is None
    no_traces = Kronika("http://tumultd:4318", token_file(tmp_path), "http://x")
    assert sending(no_traces).environment == {
        "TUMULT_DAEMON_URL": "http://tumultd:4318",
        "TUMULT_DAEMON_TOKEN": TOKEN,
    }


@pytest.mark.parametrize(
    "text,reason",
    [
        (None, "there is no token file"),
        ("", "holds no token"),
        ("not-a-token\n", "holds no token"),
    ],
)
def test_a_run_with_no_usable_token_is_kept_and_says_why(tmp_path, text, reason):
    kronika = kronika_at("http://tumultd:4318", tmp_path)
    if text is None:
        kronika.token_file.unlink()
    else:
        kronika.token_file.write_text(text)
    sent = sending(kronika)
    assert sent.arguments == ["--no-ingest"]
    assert sent.environment == {}
    assert reason in sent.refusal
    assert str(kronika.token_file) in sent.refusal
    result = check(kronika, run_folder(tmp_path), sent.refusal)
    assert result["saved"] is False
    assert "was not sent to Krönika" in result["reason"]
    assert "make demo" in result["reason"]


def test_a_token_file_that_cannot_be_read_is_named_with_the_reason(tmp_path):
    kronika = kronika_at("http://tumultd:4318", tmp_path)
    kronika.token_file.unlink()
    kronika.token_file.mkdir()
    refusal = sending(kronika).refusal
    assert refusal.startswith(f"the token file {kronika.token_file} cannot be read")


def test_a_token_that_is_gone_when_the_lab_asks_is_named(tmp_path, daemon):
    kronika = kronika_at(daemon.url, tmp_path)
    run = run_folder(tmp_path)
    kronika.token_file.unlink()
    result = check(kronika, run)
    assert result["saved"] is False
    assert result["reason"].startswith(
        f"The run was not sent to Krönika: there is no token file {kronika.token_file}"
    )
    assert daemon.seen == []


def test_a_run_krönika_holds_is_saved_with_a_link_to_it(tmp_path, daemon):
    daemon.answers[f"/api/experiments/{RUN_ID}"] = (200, {"experiment": {}}, {})
    result = check(kronika_at(daemon.url, tmp_path), run_folder(tmp_path))
    assert result == {
        "saved": True,
        "url": f"http://localhost:14318/experiments/{RUN_ID}",
        "message": "Saved in Krönika.",
    }
    assert daemon.seen == [(f"/api/experiments/{RUN_ID}", f"Bearer {TOKEN}")]


def test_a_run_another_tool_sent_is_looked_up_by_its_id(tmp_path, daemon):
    kronika = kronika_at(daemon.url, tmp_path)
    daemon.answers[f"/api/experiments/{RUN_ID}"] = (200, {"experiment": {}}, {})
    assert look_up(kronika, RUN_ID, "not used") == {
        "saved": True,
        "url": f"http://localhost:14318/experiments/{RUN_ID}",
        "message": "Saved in Krönika.",
    }
    assert look_up(kronika, "run/of mcp", "tumult-mcp did not store it.") == {
        "saved": False,
        "reason": "tumult-mcp did not store it.",
    }
    # The id is one part of the path, whatever it holds.
    assert daemon.seen[-1] == ("/api/experiments/run%2Fof%20mcp", f"Bearer {TOKEN}")
    url = daemon.url
    daemon.close()
    gone = look_up(kronika, RUN_ID, "not used")
    assert gone["saved"] is False
    assert gone["reason"].startswith(f"Krönika did not answer at {url}")


@pytest.mark.parametrize(
    "log,reason",
    [
        (
            "warming up\n" + NOT_STORED + "\n",
            "Krönika did not store the run: daemon rejected journal import: "
            "HTTP 403 Forbidden: insufficient role.",
        ),
        (
            "",
            "Krönika has no record of this run. The log of the run "
            "(tumult.log) says why.",
        ),
    ],
)
def test_a_run_krönika_does_not_hold_says_why(tmp_path, daemon, log, reason):
    result = check(kronika_at(daemon.url, tmp_path), run_folder(tmp_path, log=log))
    assert result == {"saved": False, "reason": reason}


@pytest.mark.parametrize(
    "status,headers,reason",
    [
        (401, {}, "Krönika refused the token of the labs (HTTP 401)."),
        (403, {}, "Krönika refused the token of the labs (HTTP 403)."),
        (500, {}, "Krönika answered HTTP 500 when the lab asked for the run."),
        (
            302,
            {"Location": "http://127.0.0.1:9/elsewhere"},
            "Krönika answered HTTP 302 when the lab asked for the run.",
        ),
    ],
)
def test_an_answer_that_is_not_the_run_says_what_krönika_answered(
    tmp_path, daemon, status, headers, reason
):
    daemon.answers[f"/api/experiments/{RUN_ID}"] = (status, {}, headers)
    result = check(kronika_at(daemon.url, tmp_path), run_folder(tmp_path))
    assert result["saved"] is False
    assert result["reason"].startswith(reason)
    # A redirect is not followed: the token goes to the daemon only.
    assert len(daemon.seen) == 1


def test_a_daemon_that_does_not_answer_is_named(tmp_path, daemon):
    url = daemon.url
    daemon.close()
    result = check(kronika_at(url, tmp_path), run_folder(tmp_path))
    assert result["saved"] is False
    assert result["reason"].startswith(f"Krönika did not answer at {url}")
    assert result["reason"].endswith("Start the demo stack with make demo.")


@pytest.mark.parametrize(
    "journal", [None, "status: completed\n", "experiment_id: \n", "broken\n"]
)
def test_a_run_with_no_journal_id_had_nothing_to_send(tmp_path, daemon, journal):
    result = check(kronika_at(daemon.url, tmp_path), run_folder(tmp_path, journal))
    assert result == {
        "saved": False,
        "reason": "The run left no journal with a run id, so there was nothing "
        "to send to Krönika.",
    }
    assert daemon.seen == []


DAY_ID = "5b1e-lab-gameday"
DAY_JOURNAL = (
    f"gameday_id: {DAY_ID}\ntitle: lab resilience the GameDay\n"
    "experiment_journals[2]:\n"
    "  - experiment_title: lab one\n    experiment_id: run-one\n    status: completed\n"
    "  - experiment_title: lab two\n    experiment_id: run-two\n    status: completed\n"
)
DAY_NOT_STORED = (
    "the GameDay was not stored: daemon rejected GameDay import: HTTP 400. "
    "Its journal is at gameday.journal.toon"
)


def kept_day(daemon: Daemon, *runs: str, state: str = "passed") -> None:
    """The daemon holds `runs` and the campaign of the GameDay."""
    for run in runs:
        daemon.answers[f"/api/experiments/{run}"] = (200, {"experiment": {}}, {})
    campaign = {
        "id": DAY_ID,
        "registry_id": "reg-0a1b2c3d4e5f",
        "state": state,
        "params_json": {"source": "cli", "env": "lab"},
    }
    daemon.answers[f"/api/runs/{DAY_ID}"] = (200, {"run": campaign}, {})


def saved_run(run: str) -> dict:
    return {
        "saved": True,
        "url": f"http://localhost:14318/experiments/{run}",
        "message": "Saved in Krönika.",
    }


def test_a_gameday_is_saved_when_krönika_holds_each_run_and_the_campaign(
    tmp_path, daemon
):
    kept_day(daemon, "run-one", "run-two")
    result = check(kronika_at(daemon.url, tmp_path), run_folder(tmp_path, DAY_JOURNAL))
    assert result == {
        "saved": True,
        "url": "http://localhost:14318/experiments/run-one",
        "message": "Saved in Krönika: the GameDay and its 2 runs.",
        "runs": [saved_run("run-one"), saved_run("run-two")],
        "gameday": {
            "saved": True,
            "url": "http://localhost:14318/gamedays/reg-0a1b2c3d4e5f",
            "state": "passed",
            "environment": "lab",
        },
    }
    assert [path for path, _ in daemon.seen] == [
        "/api/experiments/run-one",
        "/api/experiments/run-two",
        f"/api/runs/{DAY_ID}",
    ]


def test_a_gameday_with_a_run_krönika_does_not_hold_names_that_run(tmp_path, daemon):
    kept_day(daemon, "run-one")
    run = run_folder(tmp_path, DAY_JOURNAL, log=NOT_STORED + "\n")
    result = check(kronika_at(daemon.url, tmp_path), run)
    assert result["saved"] is False
    assert result["reason"] == (
        "Run 2 of the GameDay: Krönika did not store the run: daemon rejected "
        "journal import: HTTP 403 Forbidden: insufficient role."
    )
    assert [item["saved"] for item in result["runs"]] == [True, False]


def test_a_gameday_whose_campaign_krönika_does_not_hold_says_why(tmp_path, daemon):
    kept_day(daemon, "run-one", "run-two")
    del daemon.answers[f"/api/runs/{DAY_ID}"]
    run = run_folder(tmp_path, DAY_JOURNAL, log=DAY_NOT_STORED + "\n")
    result = check(kronika_at(daemon.url, tmp_path), run)
    assert result["saved"] is False
    assert result["reason"] == (
        "Krönika holds the runs, and not the GameDay: daemon rejected GameDay "
        "import: HTTP 400."
    )
    assert result["gameday"] == {"saved": False, "reason": result["reason"]}
    assert [item["saved"] for item in result["runs"]] == [True, True]
    del daemon.answers["/api/experiments/run-two"]
    (tmp_path / "again").mkdir()
    again = run_folder(tmp_path / "again", DAY_JOURNAL)
    quiet = check(kronika_at(daemon.url, tmp_path), again)
    assert quiet["reason"].startswith("Run 2 of the GameDay: Krönika has no record")


def test_a_gameday_that_ran_no_experiment_had_nothing_to_send(tmp_path, daemon):
    empty = f"gameday_id: {DAY_ID}\nexperiment_journals[0]:\n"
    result = check(kronika_at(daemon.url, tmp_path), run_folder(tmp_path, empty))
    assert result == {
        "saved": False,
        "reason": "The run left no journal with a run id, so there was nothing "
        "to send to Krönika.",
    }
    assert daemon.seen == []


async def test_a_lab_run_in_the_stack_is_sent_and_its_arrival_recorded(
    tmp_path, fake_tumult, daemon
):
    lab = DemoLab(
        tmp_path / "data", fake_tumult, kronika=kronika_at(daemon.url, tmp_path)
    )
    daemon.answers["/api/experiments/run-of-steady"] = (200, {}, {})
    run = await lab.start("steady")
    await lab._task
    result = await lab.get(run["id"])
    folder = tmp_path / "data" / run["id"]
    assert json.loads((folder / "args").read_text())[4:] == []
    assert json.loads((folder / "daemon").read_text()) == [daemon.url, TOKEN]
    assert result["kronika"] == {
        "saved": True,
        "url": "http://localhost:14318/experiments/run-of-steady",
        "message": "Saved in Krönika.",
    }
    assert result["events"][-1]["message"] == "Saved in Krönika."


async def test_a_lab_alone_keeps_its_runs_and_records_no_arrival(tmp_path, fake_tumult):
    lab = DemoLab(tmp_path / "data", fake_tumult)
    run = await lab.start("steady")
    await lab._task
    result = await lab.get(run["id"])
    folder = tmp_path / "data" / run["id"]
    assert json.loads((folder / "args").read_text())[4:] == ["--no-ingest"]
    assert json.loads((folder / "daemon").read_text()) == [None, None]
    assert "kronika" not in result


SLO = "lab-checkout-availability"
NO_EVENT = "The window holds no event yet, so its error budget cannot be read."


def slo_page(band: str | None, reason: str) -> dict:
    """GET /api/slos/{id} of tumultd: the newest version under slo, with the
    test advice of its window."""
    return {
        "slo": {
            "id": SLO,
            "status": "active",
            "test_advice": {
                "band": band,
                "reason": reason,
                "budget_left": None if band is None else 0.4,
                "burn_rate": None if band is None else 0.8,
            },
        },
        "versions": [],
    }


@pytest.mark.parametrize(
    "band,reason",
    [
        (
            "care",
            "40 % of the error budget is left, under 50 %: test with care, with a "
            "small blast radius and off peak.",
        ),
        (None, NO_EVENT),
    ],
)
def test_the_advice_of_an_slo_is_what_its_page_in_krönika_says(
    tmp_path, daemon, band, reason
):
    daemon.answers[f"/api/slos/{SLO}"] = (200, slo_page(band, reason), {})
    advice = slo_advice(kronika_at(daemon.url, tmp_path), SLO)
    assert advice == {"band": band, "reason": reason, "read": True}
    assert daemon.seen == [(f"/api/slos/{SLO}", f"Bearer {TOKEN}")]


def test_a_lab_alone_reads_no_advice_and_says_why():
    assert slo_advice(None, SLO) == {
        "band": None,
        "reason": "The lab runs alone, with no Krönika to read the advice from.",
        "read": False,
    }


def test_an_slo_krönika_does_not_hold_gives_no_advice_and_says_why(tmp_path, daemon):
    advice = slo_advice(kronika_at(daemon.url, tmp_path), SLO)
    assert advice == {
        "band": None,
        "reason": f"Krönika answered HTTP 404 for the SLO {SLO}.",
        "read": False,
    }


@pytest.mark.parametrize(
    "page",
    [{}, {"slo": {"test_advice": {"band": "hot", "reason": "x"}}}, {"slo": []}],
    ids=["no-slo", "no-band-of-tumult", "not-an-object"],
)
def test_an_answer_with_no_advice_tumult_gives_is_no_advice(tmp_path, daemon, page):
    daemon.answers[f"/api/slos/{SLO}"] = (200, page, {})
    advice = slo_advice(kronika_at(daemon.url, tmp_path), SLO)
    assert advice == {
        "band": None,
        "reason": f"Krönika gave no test advice for the SLO {SLO}.",
        "read": False,
    }


def test_a_krönika_that_does_not_answer_gives_no_advice_and_says_why(tmp_path, daemon):
    url = daemon.url
    daemon.close()
    advice = slo_advice(kronika_at(url, tmp_path), SLO)
    assert advice["band"] is None and advice["read"] is False
    assert advice["reason"].startswith(f"Krönika did not answer at {url}")


def test_the_password_of_a_new_demo_is_known_while_krönika_says_so(tmp_path, daemon):
    kronika = kronika_at(daemon.url, tmp_path)
    daemon.answers["/api/me"] = (200, {"demo_sign_in": True}, {})
    assert known_password(kronika) == "admin"


@pytest.mark.parametrize(
    "answer",
    [(200, {"auth_required": True}), (200, {"demo_sign_in": "yes"}), (500, {}), None],
    ids=["another-password", "no-yes-or-no", "an-error", "no-answer"],
)
def test_any_other_password_is_not_known(tmp_path, daemon, answer):
    kronika = kronika_at(daemon.url, tmp_path)
    if answer is None:
        daemon.close()
    else:
        daemon.answers["/api/me"] = (*answer, {})
    assert known_password(kronika) is None


def test_a_lab_with_no_token_gives_no_advice_and_says_why(tmp_path, daemon):
    kronika = kronika_at(daemon.url, tmp_path)
    kronika.token_file.unlink()
    advice = slo_advice(kronika, SLO)
    assert advice["read"] is False
    assert advice["reason"] == (
        f"The lab has no token for Krönika: there is no token file "
        f"{kronika.token_file}. {RESTART}"
    )
    assert daemon.seen == []
