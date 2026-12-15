"""What the page of the resilience lab reads from a journal: the windows of
the load against the outage, what the outage cost the SLO, and the promises
the run missed, in plain words."""

import copy

import pytest

from reslab.readout import (
    duration_words,
    missed_promises,
    outage_windows,
    slo_readout,
)

START_NS = 1_797_000_000_000_000_000


def at_ns(seconds: float) -> int:
    return START_NS + round(seconds * 1e9)


RTS = {
    "critical_service": True,
    "time_to_detect_s": 259.2,
    "detected_by": "page",
    "time_to_act_s": 900,
    "time_to_recover_s": 13.04,
    "projected_downtime_s": 1172.24,
    "limbs": [
        {
            "limb": "rts1772.art9.3.a",
            "over_s": 86400,
            "applies": True,
            "time_left_to_act_s": 86127.76,
            "met": False,
        },
        {
            "limb": "rts1772.art9.3.b",
            "over_s": 7200,
            "applies": True,
            "time_left_to_act_s": 6927.76,
            "met": False,
        },
    ],
    "criterion_met": False,
}
IMPACT = {
    "slo_id": "lab-checkout-availability",
    "objectives": ["back-to-normal"],
    "target": 0.995,
    "window_days": 30,
    "probes": ["checkout"],
    "valid_events": 64,
    "bad_events": 13,
    "burn_rate": 40.625,
    "budget_burned": 0.001003,
    "downtime_seen_s": 13.04,
    "recovered": True,
    "rts": RTS,
}


def journal(impact=None, recovered: float | None = 25.5):
    """A run under load: windows of 2 s from 0 to 12 s, an outage from 3 s
    to `recovered` (None: it did not recover), and the SLO impact."""
    windows = [
        {
            "ts_ns": at_ns(2 * place),
            "duration_s": 2.0,
            "error_rate": rate,
            "latency_p95_ms": 21.5,
            "requests": 360,
        }
        for place, rate in enumerate([0, 0.4, 1.0, 1.0, 0, 0])
    ]
    return {
        "ended_at_ns": at_ns(40),
        "post_result": {
            "outage_started_at_ns": at_ns(3),
            "recovered_at_ns": None if recovered is None else at_ns(recovered),
        },
        "load_result": {"samples": windows},
        "slo_impacts": [IMPACT if impact is None else impact],
    }


def test_each_window_says_when_it_ran_and_whether_it_saw_the_outage():
    rows = outage_windows(journal(recovered=7.5))
    assert [row["at_s"] for row in rows] == [0, 2, 4, 6, 8, 10]
    assert [row["in_outage"] for row in rows] == [False, True, True, True, False, False]
    assert rows[1] == {
        "at_s": 2,
        "seconds": 2.0,
        "error_rate": 0.4,
        "p95_ms": 21.5,
        "requests": 360,
        "in_outage": True,
    }


def test_windows_after_an_outage_that_did_not_end_all_saw_it():
    rows = outage_windows(journal(recovered=None))
    assert [row["in_outage"] for row in rows] == [False, True, True, True, True, True]


def test_a_run_with_no_load_or_no_outage_has_windows_that_saw_none():
    assert outage_windows({"load_result": None}) == []
    quiet = journal()
    quiet["post_result"] = {"outage_started_at_ns": None}
    assert not any(row["in_outage"] for row in outage_windows(quiet))


def test_the_slo_readout_says_what_the_outage_cost_in_plain_words():
    readout = slo_readout(journal())
    assert readout["id"] == "lab-checkout-availability"
    assert readout["budget_minutes"] == 216
    assert readout["budget_burned_pct"] == pytest.approx(0.1003)
    assert (readout["bad_events"], readout["valid_events"]) == (13, 64)
    assert readout["budget_words"] == (
        "The outage cost 0.10 % of the error budget of 30 days: 13.0 s of the "
        "216 minutes of full outage that a target of 99.5 % allows."
    )
    assert readout["rts"] == {
        "time_to_detect_s": 259.2,
        "detected_by": "page",
        "time_to_act_s": 900,
        "time_to_recover_s": 13.04,
        "projected_downtime_s": 1172.24,
        "limit_s": 7200,
        "time_left_to_act_s": 6927.76,
        "met": False,
    }
    assert readout["rts_words"] == (
        "Handled as fast as in this run, the outage would last 19 min 32 s: the "
        "page alert fires after 4 min 19 s, the team takes 15 min to act, and the "
        "checkout works again after 13.0 s. That is below the 2 h of service "
        "downtime of RTS 2024/1772 Art. 9(3)(b), so it does not cross the duration "
        "threshold: the team would have 1 h 55 min left to act."
    )


def test_an_outage_that_passes_the_limit_meets_one_criterion_and_no_more():
    impact = copy.deepcopy(IMPACT)
    impact["rts"].update(projected_downtime_s=7400.0, criterion_met=True)
    impact["rts"]["limbs"][1].update(time_left_to_act_s=-200.0, met=True)
    words = slo_readout(journal(impact))["rts_words"]
    assert words.endswith(
        "That is longer than the 2 h of service downtime of RTS 2024/1772 Art. "
        "9(3)(b): it crosses the duration threshold, which is 1 of the 2 criteria "
        "Art. 8(1)(b) needs for a major incident."
    )


def test_an_outage_over_the_limit_of_a_service_of_no_known_criticality_cannot_tell():
    # The downtime limb holds only for a service that supports critical or
    # important functions; a run whose target names no criticality cannot
    # tell whether it does.
    impact = copy.deepcopy(IMPACT)
    impact["rts"].update(
        critical_service=None, projected_downtime_s=7400.0, criterion_met=None
    )
    impact["rts"]["limbs"][1].update(applies=None, time_left_to_act_s=-200.0, met=None)
    words = slo_readout(journal(impact))["rts_words"]
    assert words.endswith(
        "That is longer than the 2 h of service downtime of RTS 2024/1772 Art. "
        "9(3)(b), but the target of the run names no criticality, so the run "
        "cannot tell whether that limb holds for the service."
    )


def test_an_outage_no_alert_would_detect_has_no_reading():
    impact = copy.deepcopy(IMPACT)
    for name in ("time_to_detect_s", "detected_by", "projected_downtime_s"):
        del impact["rts"][name]
    for limb in impact["rts"]["limbs"]:
        del limb["time_left_to_act_s"]
        limb["met"] = None
    impact["rts"]["criterion_met"] = None
    readout = slo_readout(journal(impact))
    assert readout["rts"]["met"] is None
    assert readout["rts_words"] == (
        "No alert of the SLO fires at the error share of this outage, so nothing "
        "would detect it, and the run cannot tell how long it would last."
    )


def test_an_outage_that_did_not_end_is_a_lower_bound():
    impact = copy.deepcopy(IMPACT)
    impact.update(recovered=False, downtime_seen_s=31.0)
    readout = slo_readout(journal(impact, recovered=None))
    assert readout["rts_words"] == (
        "The checkout did not work again while Tumult watched, so 31.0 s is a "
        "lower bound, and the run cannot tell how the outage reads against "
        "RTS 2024/1772."
    )


def test_an_slo_that_saw_no_outage_says_so():
    impact = {
        **IMPACT,
        "bad_events": 0,
        "budget_burned": 0.0,
        "downtime_seen_s": 0.0,
        "recovered": None,
        "rts": None,
    }
    readout = slo_readout(journal(impact))
    assert readout["rts"] is None
    assert readout["budget_words"] == (
        "The SLO saw no outage: the run cost 0.00 % of its error budget of 30 days."
    )
    assert readout["rts_words"] == (
        "The SLO saw no outage, so there is nothing to read against RTS 2024/1772."
    )


def test_a_run_whose_slo_had_no_events_cannot_say_what_it_cost():
    impact = {"slo_id": "lab-checkout-availability", "valid_events": 0}
    readout = slo_readout(journal(impact))
    assert readout["budget_burned_pct"] is None
    assert readout["budget_words"] == (
        "The run gave the SLO no events, so it cannot say what the outage cost."
    )


def test_a_run_that_names_no_slo_has_no_readout():
    assert slo_readout({"slo_impacts": []}) is None
    assert slo_readout({}) is None
    assert slo_readout({"slo_impacts": ["broken"]}) is None


@pytest.mark.parametrize(
    "seconds,words",
    [
        (4.44, "4.4 s"),
        (59.96, "60.0 s"),
        (60, "1 min"),
        (1172.24, "19 min 32 s"),
        (6927.76, "1 h 55 min"),
        (86400, "24 h"),
    ],
)
def test_a_duration_reads_in_plain_units(seconds, words):
    assert duration_words(seconds) == words


def objective(name, metric, threshold, observed, state="breached"):
    return {
        "id": name,
        "metric": metric,
        "operator": "lte",
        "threshold": threshold,
        "observed": observed,
        "state": state,
    }


def test_a_missed_promise_of_the_load_is_said_in_plain_words():
    objectives = [
        objective("p95-at-most-50ms", "load.latency_p95_ms", 50, 121.4),
        objective("no-errors", "load.error_rate", 0.01, 0.035),
        objective("rto", "recovery.mttr_s", 30, 41.2),
        objective("back-to-normal", "post.availability", 0.99, 1.0, "met"),
    ]
    assert missed_promises(objectives) == [
        "p95 of the checkout: 121 ms, and the promise is at most 50 ms.",
        "Failed checkouts: 3.5 %, and the promise is at most 1 %.",
        "RTO: the orders app took no orders for 41.2 s, and the target is 30 s.",
    ]


def test_a_missed_promise_with_no_number_says_it_is_breached():
    unread = objective("p95-at-most-50ms", "load.latency_p95_ms", 50, None)
    assert missed_promises([unread]) == ["p95-at-most-50ms: the target is breached."]
