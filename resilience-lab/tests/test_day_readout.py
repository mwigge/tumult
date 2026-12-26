"""What the page of the resilience lab reads from the journal of a GameDay:
the score of the day against the bar and the exit code, each run with its
verdicts, its time in the day and the forecast it was judged on, and the
windows of the shared load with the run each saw."""

import copy
import json

import pytest

from reslab.readout import day_readout, day_runs, day_windows

START_NS = 1_797_000_000_000_000_000


def at_ns(seconds: float) -> int:
    return START_NS + round(seconds * 1e9)


def window(at_s: float, error_rate: float = 0.0) -> dict:
    return {
        "ts_ns": at_ns(at_s),
        "duration_s": 2.0,
        "vus": 4,
        "requests": 360,
        "throughput_rps": 180.0,
        "latency_p95_ms": 22.0,
        "error_rate": error_rate,
    }


def http_line(body: dict) -> str:
    """The line a tumult-http step prints when it got `body`."""
    line = {"body": json.dumps(body), "host": "shop", "port": 5000, "status": 200}
    return json.dumps(line)


FALLBACK = {
    "experiment_title": "lab resilience gameday a slow third party on build 1.5.0",
    "experiment_id": "run-one",
    "kind": "chaos",
    "status": "completed",
    "started_at_ns": at_ns(0.2),
    "ended_at_ns": at_ns(33.1),
    "method_results": [
        {
            "name": "how-the-shop-paid",
            "output": http_line({"payment": {"fallbacks": 1}}),
            "started_at_ns": at_ns(30),
        },
        # A step that prints no line of tumult-http gives its text.
        {"name": "hold-to-the-end", "output": '{"held_s": 3.0}'},
    ],
    "objectives": {
        "verdicts": [
            {
                "nfr_id": "checkouts-work",
                "metric": "during.availability",
                "operator": "gte",
                "threshold": 0.99,
                "observed": 1.0,
                "state": "met",
            }
        ]
    },
    "estimate": None,
    "analysis": None,
    "load_result": None,
}
PAYDAY = {
    "experiment_title": "lab resilience gameday payday failover of the checkout",
    "experiment_id": "run-two",
    "kind": "dr",
    "status": "completed",
    "started_at_ns": at_ns(33.2),
    "ended_at_ns": at_ns(82.0),
    "method_results": [
        {
            "name": "orders-app-writes-to-the-standby",
            "output": http_line({"server": "lab-pg-standby:5432", "status": "ok"}),
            "started_at_ns": at_ns(60),
        }
    ],
    "objectives": {
        "rto_target_s": 30,
        "rto_measured_s": 11.4,
        "rpo_target_s": 5,
        "rpo_measured_s": 0.3,
        "verdicts": [
            {"nfr_id": "rto", "state": "met", "threshold": 30, "observed": 11.4},
            {"nfr_id": "rpo", "state": "met", "threshold": 5, "observed": 0.3},
        ],
    },
    "estimate": {
        "expected_outcome": "recovered",
        "expected_recovery_s": 15,
        "rationale": "Run sheet forecast: RTO about 15 s and RPO under 5 s",
    },
    "analysis": {
        "estimate_accuracy": 1.0,
        "estimate_recovery_delta_s": -3.6,
        "resilience_score": 1.0,
    },
    "load_result": None,
}
DAY = {
    "gameday_id": "day-1",
    "title": "lab resilience the GameDay",
    "started_at_ns": at_ns(0),
    "ended_at_ns": at_ns(100.5),
    "experiment_journals": [FALLBACK, PAYDAY],
    "load_result": {
        "started_at_ns": at_ns(0),
        "error_rate": 0.11,
        "samples": [window(2 * place) for place in range(17)]
        + [window(34 + 2 * place) for place in range(6)]
        + [window(46, 1.0), window(48, 1.0), window(50, 1.0), window(52, 1.0)]
        + [window(54 + 2 * place) for place in range(14)]
        + [window(82 + 2 * place) for place in range(9)],
    },
    "resilience_score": {
        "pass_rate": 1,
        "recovery_compliance": 1,
        "load_impact_tolerance": 0.89,
        "compliance_coverage": 1,
        "overall": 0.9725,
    },
    "stopped": None,
}
FACTS = {
    "gameday.score": 0.9725,
    "gameday.pass_rate": 1,
    "gameday.recovery": 1,
    "gameday.load_impact": 0.89,
    "gameday.compliance": 1,
    "gameday.runs": 2,
    "gameday.stopped": False,
    "gameday.passed": True,
}


def test_the_score_of_the_day_says_its_parts_the_bar_and_the_exit_code():
    readout = day_readout(DAY, FACTS, 0)
    assert readout == {
        "score": 0.9725,
        "pass_rate": 1,
        "recovery": 1,
        "load_impact": 0.89,
        "compliance": 1,
        "bar": 0.9,
        "passed": True,
        "stopped": None,
        "exit_code": 0,
        "exit_follows_score": True,
        "words": "The score of the day is 0.97, at or above the bar of 0.90, so "
        "tumult gameday run exited 0.",
    }


@pytest.mark.parametrize(
    "score,stopped,exit_code,words",
    [
        (
            0.86,
            None,
            1,
            "The score of the day is 0.86, below the bar of 0.90, so tumult "
            "gameday run exited 1.",
        ),
        (
            0.97,
            {"experiment": "gameday-payday.toon", "position": 2, "reason": "x"},
            1,
            "The day stopped at run 2 (gameday-payday.toon): x. A GameDay that "
            "stops fails whatever its score, so tumult gameday run exited 1.",
        ),
        (
            0.97,
            None,
            1,
            "The score of the day is 0.97, at or above the bar of 0.90, and yet "
            "tumult gameday run exited 1: a run or the GameDay was not stored. "
            "Its log (tumult.log) says why.",
        ),
    ],
    ids=["below-the-bar", "stopped", "not-stored"],
)
def test_the_words_of_the_score_say_why_the_command_exited_as_it_did(
    score, stopped, exit_code, words
):
    day = copy.deepcopy(DAY)
    day["stopped"] = stopped
    facts = FACTS | {
        "gameday.score": score,
        "gameday.stopped": stopped is not None,
        "gameday.passed": stopped is None and score >= 0.9,
    }
    readout = day_readout(day, facts, exit_code)
    assert readout["words"] == words
    assert readout["exit_follows_score"] is (words.count("and yet") == 0)


def test_each_run_has_its_verdicts_its_time_in_the_day_and_its_forecast():
    fallback, payday = day_runs(DAY)
    assert fallback == {
        "number": 1,
        "title": "lab resilience gameday a slow third party on build 1.5.0",
        "kind": "chaos",
        "status": "completed",
        "from_s": 0.2,
        "to_s": 33.1,
        "own_load": False,
        "objectives": [
            {
                "id": "checkouts-work",
                "metric": "during.availability",
                "operator": "gte",
                "threshold": 0.99,
                "observed": 1.0,
                "state": "met",
                "recovered": None,
            }
        ],
        "recovery": None,
        # A tumult-http step gives the JSON body it got.
        "printed": {
            "how-the-shop-paid": {"payment": {"fallbacks": 1}},
            "hold-to-the-end": '{"held_s": 3.0}',
        },
        "forecast": None,
    }
    assert (payday["number"], payday["kind"], payday["from_s"]) == (2, "dr", 33.2)
    assert payday["recovery"]["rto_measured_s"] == 11.4
    assert payday["printed"] == {
        "orders-app-writes-to-the-standby": {
            "server": "lab-pg-standby:5432",
            "status": "ok",
        }
    }
    assert payday["forecast"] == {
        "expected_outcome": "recovered",
        "expected_recovery_s": 15,
        "expected_data_loss": None,
        "rationale": "Run sheet forecast: RTO about 15 s and RPO under 5 s",
        "accuracy": 1.0,
        "recovery_delta_s": -3.6,
        "data_loss_correct": None,
    }


def test_the_windows_of_the_shared_load_say_the_run_each_saw():
    windows = day_windows(DAY)
    assert len(windows) == 50
    assert windows[0] == {
        "at_s": 0.0,
        "seconds": 2.0,
        "error_rate": 0.0,
        "p95_ms": 22.0,
        "requests": 360,
        "run": 1,
    }
    runs = [item["run"] for item in windows]
    # A window belongs to the run its middle falls in; the last ones come
    # after the second run, while the shared load runs to the end of its plan.
    assert runs[:17] == [1] * 17
    assert runs[17:41] == [2] * 24
    assert runs[41:] == [None] * 9
    failed = [item["at_s"] for item in windows if item["error_rate"] > 0]
    assert failed == [46.0, 48.0, 50.0, 52.0]


def test_a_day_with_no_load_or_no_run_reads_empty():
    bare = {"gameday_id": "d", "experiment_journals": [], "load_result": None}
    assert day_windows(bare) == []
    assert day_runs(bare) == []
