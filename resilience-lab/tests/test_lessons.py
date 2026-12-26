"""The lessons of the resilience lab: the manifest, the experiment, the SLO
file and the checks, judged on the journal of the lesson (tests/journals,
see conftest)."""

import copy
import json
import re
import shutil
from pathlib import Path

import pytest
import yaml
from conftest import FALLBACK, PAYDAY, SLOW

from drlab.engine import fill_values
from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.manifest import ManifestError
from perflab.engine import SLO_FILE as SHOP_SLO
from reslab.engine import LESSONS, lesson_plan, load_lessons, slo_values

REPO = Path(__file__).resolve().parents[2]
FOLDER = LESSONS.parent
# The values the experiment of the lesson names. The lab fills them in for
# each run (ResilienceLab._experiment_text), with others it does not name.
VALUES = {
    "checkout",
    "orders",
    "pg_primary",
    "ledger",
}


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


@pytest.fixture(scope="module")
def lesson(manifest):
    return manifest.lesson("payday-failover")


@pytest.fixture(scope="module")
def experiment(lesson):
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def org_function(function_id: str) -> dict:
    org = yaml.safe_load((REPO / "demo/kronika/org.yaml").read_text())
    return next(item for item in org["functions"] if item["id"] == function_id)


def test_the_resilience_lab_starts_with_the_payday_failover(manifest, lesson):
    assert manifest.lab == "resilience"
    assert [(item.id, item.order, item.requires) for item in manifest.lessons] == [
        ("payday-failover", 1, []),
        ("slow-third-party", 2, ["payday-failover"]),
        ("timeout-and-fallback", 3, ["slow-third-party"]),
        ("the-gameday", 4, ["timeout-and-fallback"]),
        ("read-the-evidence", 5, ["the-gameday"]),
        ("budget-to-evidence", 6, ["read-the-evidence"]),
    ]
    assert lesson.title == "Payday failover"
    assert [phase.id for phase in lesson.phases] == ["prepare", "run", "judge"]
    assert lesson.timeout_s == 300
    # The lab has no target of its own: it reads the one SLO file of the shop.
    assert lesson.slo == "shop"
    assert lesson.slo_file == SHOP_SLO
    assert not (FOLDER / "slos").exists()


def test_each_check_of_the_lesson_passes_on_the_journal_of_its_run(lesson):
    results = check_results(lesson, journal_facts(PAYDAY))
    assert [(check["fact"], check["passed"]) for check in results] == [
        ("status", True),
        ("hypothesis_after", True),
        ("objectives.rto", True),
        ("rto_measured_s", True),
        ("objectives.rpo", True),
        ("objectives.back-to-normal", True),
        ("step.orders-app-writes-to-the-standby.body.server", True),
        ("windows.cover_outage", True),
        ("windows.with_errors_during_outage", True),
        ("slo.lab-checkout-availability.downtime_seen_s", True),
        ("slo.lab-checkout-availability.budget_burned", True),
        ("slo.lab-checkout-availability.rts_met", True),
    ]


@pytest.mark.parametrize(
    "old,new,fact",
    [
        # A run that never failed over: the orders app writes to the primary.
        (
            "lab-pg-standby:5432",
            "lab-pg-primary:5432",
            "step.orders-app-writes-to-the-standby.body.server",
        ),
        # An outage that costs more than 1 % of the budget.
        (
            "budget_burned: 0.0008157422680082629",
            "budget_burned: 0.0213",
            "slo.lab-checkout-availability.budget_burned",
        ),
        # A load that ended before the checkout came back.
        (
            "  recovered_at_ns: 1797252550576143617",
            "  recovered_at_ns: 1797252590576143617",
            "windows.cover_outage",
        ),
        # The RPO is over its target.
        (
            "      observed: 0.3\n      state: met\n      margin: 4.7",
            "      observed: 6.3\n      state: breached\n      margin: -1.3",
            "objectives.rpo",
        ),
    ],
    ids=["no-failover", "budget", "windows", "rpo"],
)
def test_a_run_that_did_not_teach_the_lesson_fails_the_check_that_says_so(
    tmp_path, lesson, old, new, fact
):
    text = PAYDAY.read_text()
    assert text.count(old) == 1, old
    path = tmp_path / "journal.toon"
    path.write_text(text.replace(old, new))
    failed = [
        check["fact"]
        for check in check_results(lesson, journal_facts(path))
        if not check["passed"]
    ]
    assert failed == [fact]


def test_the_experiment_tests_the_checkout_of_the_lab_shop_under_load(experiment):
    assert experiment["title"].startswith("lab resilience ")
    assert experiment["kind"] == "dr"
    # The function Checkout of Tumult Learning Lab is critical, so the
    # downtime limb of RTS 2024/1772 holds for it.
    assert org_function("lab-0001")["services"] == ["shop"]
    assert experiment["target"] == {
        "system": "shop",
        "technology": "http",
        "environment": "lab",
        "criticality": org_function("lab-0001")["tier"],
    }
    assert experiment["load"] == {
        "tool": "oha",
        "script": "${checkout}",
        "vus": 4,
        "duration_s": 60,
        "profile": {"type": "soak", "sample_interval_s": 2},
    }
    assert (experiment["rto_target_s"], experiment["rpo_target_s"]) == (30, 5)
    assert experiment["regulatory"]["scenarios"] == ["switchover", "ict_asset_failure"]


def test_the_method_lasts_longer_than_the_load(experiment):
    # The load ends after its last window only when the method runs that
    # long: a window that never ran would make the run deviated.
    method = {step["name"]: step for step in experiment["method"]}
    writes = method["write-under-load"]["provider"]["arguments"]["duration"]
    decide = method["orders-app-lost-the-primary"]["pause_after_s"]
    hold = float(method["hold-for-the-load"]["provider"]["arguments"]["seconds"])
    assert writes + decide + hold > experiment["load"]["duration_s"]
    # The outage falls well inside the load: after 15 s, for about 12 s.
    assert writes + decide < experiment["load"]["duration_s"] / 2


def test_the_switch_is_the_promote_of_the_postgres_plugin(experiment):
    # Only a run of tumult-db-postgres promote-replica counts for the
    # switchover row of DORA.
    promote = next(
        step for step in experiment["method"] if step["name"] == "promote-the-standby"
    )
    assert promote["provider"]["plugin"] == "tumult-db-postgres"
    assert promote["provider"]["function"] == "promote-replica"
    assert promote["provider"]["arguments"]["pg_host"] == "lab-pg-standby"


def test_the_experiment_names_the_values_the_lab_fills_in_and_no_other(lesson):
    text = lesson.experiment_file.read_text()
    assert set(re.findall(r"\$\{(\w+)\}", text)) == VALUES
    filled = fill_values(text, {name: f"/value/{name}" for name in VALUES})
    # The control token is Tumult's to fill, from the environment of the run.
    assert re.findall(r"\$\{[^}]*\}", filled) == ["${secrets.lab.control_token}"]
    journal_reader.read_toon(filled)


def test_the_slo_file_is_an_slo_an_objective_of_the_experiment_names(
    lesson, experiment
):
    slo = yaml.safe_load(lesson.slo_file.read_text())
    assert slo["id"] == "lab-checkout-availability"
    assert (slo["service"], slo["environment"]) == ("shop", "lab")
    assert slo["function"] == "lab-0001"
    # Each sample of the probe checkout is one event of the SLO.
    assert slo["sli"]["kind"] == "availability"
    assert slo["sli"]["operations"] == ["checkout"]
    assert slo["objective"] == {"target": 0.995, "window_days": 30}
    assert [alert["name"] for alert in slo["alerting"]] == ["page", "ticket"]
    named = [item for item in experiment["nfr"] if item.get("slo")]
    assert [(item["id"], item["slo"]) for item in named] == [
        ("back-to-normal", "lab-checkout-availability")
    ]
    assert slo_values(lesson.slo_file) == {
        "id": "lab-checkout-availability",
        "target": "0.995",
        "window_days": "30",
    }


def test_the_plan_of_the_lesson_names_its_load_its_steps_and_its_slo(lesson):
    plan = lesson_plan(lesson)
    assert plan["system"] == "shop"
    assert (plan["users"], plan["seconds"], plan["window_s"]) == (4, 60, 2)
    assert plan["slo"] == {
        "id": "lab-checkout-availability",
        "target": 0.995,
        "window_days": 30,
    }


def test_the_right_answer_is_the_second_choice(lesson):
    assert lesson.predict.choices.index(lesson.predict.answer) == 1


def test_the_lesson_resets_the_pair_and_switches_the_shop_before_and_after(lesson):
    before = [(hook.target, hook.call, hook.body) for hook in lesson.before]
    after = [(hook.target, hook.call, hook.body) for hook in lesson.after]
    pair = [
        ("lab-pg-standby", "/stop", {"mode": "fast"}),
        ("lab-pg-primary", "/start", {}),
        ("lab-pg-standby", "/reset", {}),
    ]
    assert before == pair + [
        ("shop", "/admin/build", {"build": "1.0.0", "downstream": True})
    ]
    # The shop goes back first, so a failed reset of the pair leaves the
    # performance lab a shop that works alone.
    assert after == [("shop", "/admin/build", {"build": "1.0.0"})] + pair


def copy_lab(tmp_path: Path) -> Path:
    """A copy of the folder of the lessons; the path of its manifest."""
    folder = tmp_path / "reslab"
    shutil.copytree(FOLDER, folder, ignore=shutil.ignore_patterns("__pycache__", "web"))
    return folder / "lessons.json"


def broken(tmp_path: Path, change, index: int = 0) -> ManifestError:
    """The error a copy of the manifest gives with lesson `index` changed."""
    path = copy_lab(tmp_path)
    manifest = json.loads(path.read_text())
    change(manifest["lessons"][index], path.parent)
    path.write_text(json.dumps(manifest))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    return refused.value


def experiment_text(
    folder: Path, old: str, new: str, name: str = "payday-failover"
) -> None:
    path = folder / f"experiments/{name}.toon"
    text = path.read_text()
    assert text.count(old) == 1, old
    path.write_text(text.replace(old, new))


@pytest.mark.parametrize(
    "field,words,change",
    [
        (
            "lessons[0].slo",
            "the SLO file names the SLO lab-checkout-availability, and no "
            "objective of the experiment names it (lab-other)",
            lambda lesson, folder: experiment_text(
                folder,
                "    slo: lab-checkout-availability\n",
                "    slo: lab-other\n",
            ),
        ),
        (
            "lessons[0].slo",
            "names no target with an SLO file: use shop",
            lambda lesson, folder: lesson.update(slo="orders"),
        ),
        (
            "lessons[0].slo",
            "String should match pattern",
            lambda lesson, folder: lesson.update(slo="../outside.slo.yaml"),
        ),
        (
            "lessons[0].slo",
            "a failover lesson reads its outage against an SLO: name the target "
            "whose SLO it reads in slo",
            lambda lesson, folder: lesson.pop("slo"),
        ),
        (
            "lessons[0].experiment",
            "tests the shop, target.system shop, through a failover",
            lambda lesson, folder: experiment_text(
                folder, "  system: shop\n", "  system: dr-orders\n"
            ),
        ),
        (
            "lessons[0].experiment",
            "a slow payment provider (kind chaos with no rto_target_s)",
            lambda lesson, folder: experiment_text(
                folder, "kind: dr\n", "kind: chaos\n"
            ),
        ),
        (
            "lessons[0].experiment",
            "loads the checkout of the shop with oha: load.script ${checkout}",
            lambda lesson, folder: experiment_text(
                folder, "  script: ${checkout}\n", "  script: ${orders}\n"
            ),
        ),
        (
            "lessons[0].experiment",
            "loads the shop in windows: a soak profile with sample_interval_s",
            lambda lesson, folder: experiment_text(
                folder, "    sample_interval_s: 2\n", ""
            ),
        ),
        (
            "lessons[0].before[3].target",
            "the lab has no target dr-orders to call",
            lambda lesson, folder: lesson["before"][3].update(target="dr-orders"),
        ),
        (
            "lessons[0].before",
            "a failover lesson has the shop call the orders app: a build call "
            'before the run with "downstream": true',
            lambda lesson, folder: lesson["before"][3]["body"].update(
                downstream="payment"
            ),
        ),
    ],
    ids=[
        "slo-of-no-objective",
        "slo-missing",
        "slo-outside",
        "slo-not-named",
        "other-system",
        "not-dr",
        "load-elsewhere",
        "no-windows",
        "hook-to-another-target",
        "failover-that-pays",
    ],
)
def test_a_broken_lesson_stops_the_lab_and_names_the_field(
    tmp_path, field, words, change
):
    refused = broken(tmp_path, change)
    assert field in refused.fields
    assert words in str(refused)


@pytest.mark.parametrize(
    "field,words,change",
    [
        (
            "lessons[1].experiment",
            "a slow payment provider (kind chaos with no rto_target_s)",
            lambda lesson, folder: experiment_text(
                folder, "kind: chaos\n", "kind: robustness\n", "slow-third-party"
            ),
        ),
        (
            "lessons[1].experiment",
            "a slow payment provider (kind chaos with no rto_target_s)",
            lambda lesson, folder: experiment_text(
                folder,
                "kind: chaos\n",
                "kind: chaos\nrto_target_s: 30\n",
                "slow-third-party",
            ),
        ),
        (
            "lessons[1].before",
            "a lesson of a slow payment provider has the shop pay at the payment "
            'provider: a build call before the run with "downstream": "payment"',
            lambda lesson, folder: lesson["before"][1]["body"].update(downstream=True),
        ),
        (
            "lessons[1].before",
            "a lesson of a slow payment provider has the shop pay at the payment "
            "provider",
            lambda lesson, folder: lesson.pop("before"),
        ),
        (
            "lessons[1].slo",
            "the SLO file names the SLO lab-checkout-availability, and no "
            "objective of the experiment names it (none)",
            lambda lesson, folder: lesson.update(slo="shop"),
        ),
    ],
    ids=["not-chaos", "with-an-rto", "calls-the-orders-app", "no-hooks", "slo"],
)
def test_a_broken_slow_third_party_stops_the_lab_and_names_the_field(
    tmp_path, field, words, change
):
    refused = broken(tmp_path, change, index=1)
    assert field in refused.fields
    assert words in str(refused)


SLOW_LESSONS = ("slow-third-party", "timeout-and-fallback")
# The values the lab fills in for a lesson of a slow payment provider.
PAYMENT_VALUES = {"checkout", "payment", "shop"}
# The longest fault the teaching API of the chaos lab takes, and the p95 of
# the baseline lesson of the performance lab: 4 users on build 1.0.0, a
# checkout of 20 ms plus the call to the payment provider.
LEASE_S = 15
BASELINE_P95_MS = 22


def slow_experiment(manifest, lesson_id: str) -> dict:
    return journal_reader.read_toon(
        manifest.lesson(lesson_id).experiment_file.read_text()
    )


@pytest.mark.parametrize("lesson_id", SLOW_LESSONS)
def test_a_slow_third_party_loads_the_checkout_while_the_provider_is_slow(
    manifest, lesson_id
):
    experiment = slow_experiment(manifest, lesson_id)
    assert experiment["title"].startswith("lab resilience a slow third party ")
    assert experiment["kind"] == "chaos"
    assert "rto_target_s" not in experiment
    assert experiment["target"] == {
        "system": "shop",
        "technology": "http",
        "environment": "lab",
        "criticality": org_function("lab-0001")["tier"],
    }
    assert experiment["load"] == {
        "tool": "oha",
        "script": "${checkout}",
        "vus": 4,
        "duration_s": 30,
        "profile": {"type": "soak", "sample_interval_s": 2},
    }
    assert [
        (item["id"], item["metric"], item["operator"], item["threshold"])
        for item in experiment["nfr"]
    ] == [
        ("p95-at-most-50ms", "load.latency_p95_ms", "lte", 50),
        ("no-errors", "load.error_rate", "lte", 0.01),
    ]
    assert experiment["regulatory"]["scenarios"] == ["third_party_failure"]
    text = manifest.lesson(lesson_id).experiment_file.read_text()
    assert set(re.findall(r"\$\{(\w+)\}", text)) == PAYMENT_VALUES


@pytest.mark.parametrize("lesson_id", SLOW_LESSONS)
def test_the_provider_stays_slow_from_the_fourth_second_to_the_end_of_the_load(
    manifest, lesson_id
):
    experiment = slow_experiment(manifest, lesson_id)
    at, leases = 0.0, []
    for step in experiment["method"]:
        arguments = step["provider"]["arguments"]
        if step["provider"].get("plugin") == "tumult-hold":
            at += float(arguments["seconds"])
            continue
        if arguments.get("url") == "${payment}/fault":
            lasting = arguments["json"]["duration_s"]
            assert arguments["json"]["fault"] == "latency"
            assert lasting <= LEASE_S
            leases.append((at, at + lasting))
    # The method lasts as long as the load, so every window runs.
    assert at > experiment["load"]["duration_s"]
    assert leases[0][0] == 4
    # Each lease starts before the one before it ends, and the last one
    # lasts to the end of the load.
    for (_, end), (start, _) in zip(leases, leases[1:], strict=False):
        assert start < end
    assert leases[-1][1] >= experiment["load"]["duration_s"]
    assert experiment["method"][-1]["name"] == "how-the-shop-paid"
    [rollback] = experiment["rollbacks"]
    assert rollback["provider"]["arguments"]["url"] == "${payment}/reset"


def test_the_two_runs_differ_in_the_build_of_the_shop_alone(manifest):
    slow, fallback = (slow_experiment(manifest, name) for name in SLOW_LESSONS)
    for part in ("load", "nfr", "steady_state_hypothesis", "method", "rollbacks"):
        assert slow[part] == fallback[part], part
    builds = [
        hook.body
        for name in SLOW_LESSONS
        for hook in manifest.lesson(name).before
        if hook.target == "shop"
    ]
    assert builds == [
        {"build": "1.0.0", "downstream": "payment"},
        {"build": "1.5.0", "downstream": "payment"},
    ]


@pytest.mark.parametrize("lesson_id", SLOW_LESSONS)
def test_a_slow_third_party_ends_the_fault_first_and_puts_the_shop_back_after(
    manifest, lesson_id
):
    lesson = manifest.lesson(lesson_id)
    before = [(hook.target, hook.call) for hook in lesson.before]
    after = [(hook.target, hook.call, hook.body) for hook in lesson.after]
    assert before == [("chaos-target", "/reset"), ("shop", "/admin/build")]
    # Back to the shop alone on build 1.0.0, as the performance lab and
    # Payday failover expect, and the provider with no fault.
    assert after == [
        ("shop", "/admin/build", {"build": "1.0.0"}),
        ("chaos-target", "/reset", {}),
    ]
    assert lesson.slo is None


def test_the_right_answers_say_what_the_users_see(manifest):
    slow, fallback = (manifest.lesson(name).predict for name in SLOW_LESSONS)
    assert slow.choices.index(slow.answer) == 1
    assert fallback.choices.index(fallback.answer) == 2


def test_the_fallback_run_keeps_its_p95_within_one_and_a_half_times_the_baseline(
    manifest,
):
    lesson = manifest.lesson("timeout-and-fallback")
    [bound] = [check for check in lesson.checks if check.fact == "load.latency_p95_ms"]
    assert (bound.op, bound.value) == ("at_most", 1.5 * BASELINE_P95_MS)


@pytest.mark.parametrize(
    "lesson_id,journal",
    [("slow-third-party", SLOW), ("timeout-and-fallback", FALLBACK)],
)
def test_each_check_of_a_slow_third_party_passes_on_the_journal_of_its_run(
    manifest, lesson_id, journal
):
    results = check_results(manifest.lesson(lesson_id), journal_facts(journal))
    assert [check["fact"] for check in results if not check["passed"]] == []


def test_without_a_timeout_the_p95_follows_the_provider_and_no_checkout_fails():
    facts = journal_facts(SLOW)
    assert facts["load.latency_p95_ms"] > 100
    assert facts["load.error_rate"] == 0
    assert facts["step.how-the-shop-paid.body.payment.fallbacks"] == 0


def test_with_the_breaker_the_p95_stays_near_the_baseline():
    facts = journal_facts(FALLBACK)
    assert facts["load.latency_p95_ms"] <= 1.5 * BASELINE_P95_MS
    assert facts["load.error_rate"] == 0
    assert facts["step.how-the-shop-paid.body.payment.fallbacks"] >= 1


EVIDENCE = "read-the-evidence"
# The lesson Read the evidence is the fifth: its place in the manifest.
EVIDENCE_PLACE = 4


def test_the_last_lesson_reads_the_evidence_of_the_lessons_before_in_kronika(
    manifest,
):
    lesson = manifest.lesson(EVIDENCE)
    assert (lesson.kind, lesson.title) == ("read", "Read the evidence")
    assert (lesson.predict, lesson.slo, lesson.forecast) == (None, None, None)
    assert [item.kronika for item in lesson.reading] == [
        "/dr?target=shop&environment=lab",
        "/experiments?range=7d&target=shop&q=slow%20third%20party",
        "/gamedays",
        "/scores?view=dora&lei=TMLT00LEARNLAB000165",
    ]
    # tumult-api/tests/api/resilience_lab_evidence.rs checks each answer
    # against what Krönika shows the user learner after lessons 1 to 4.
    assert [question.id for question in lesson.questions] == [
        "failover-targets",
        "slo-cost",
        "slow-p95",
        "gameday-score",
        "switchover",
        "capacity",
        "scenarios",
    ]
    # The right answer is not in one place, so no pattern gives it away.
    places = {q.choices.index(q.answer) for q in lesson.questions}
    assert places == {0, 1, 2}


def test_the_evidence_is_read_under_tumult_learning_lab_never_demo_firm(manifest):
    org = yaml.safe_load((REPO / "demo/kronika/org.yaml").read_text())
    entities = {item["lei"]: item["name"] for item in org["legal_entities"]}
    [dora] = [item.kronika for item in manifest.lesson(EVIDENCE).reading][3:]
    lei = dora.rsplit("lei=", 1)[1]
    assert entities[lei] == "Tumult Learning Lab"
    for item in manifest.lesson(EVIDENCE).reading:
        assert "environment=demo" not in item.kronika
        assert "Demo Firm" not in item.summary


def test_the_experiments_link_finds_both_runs_of_a_slow_third_party(manifest):
    link = manifest.lesson(EVIDENCE).reading[1].kronika
    query = dict(part.split("=", 1) for part in link.split("?", 1)[1].split("&"))
    words = query["q"].replace("%20", " ")
    # The Experiments page takes the ranges 24h, 7d and 14d: a lab session
    # of the week before is still there.
    assert query["range"] in {"24h", "7d", "14d"}
    for name in ("slow-third-party", "timeout-and-fallback"):
        lesson = manifest.lesson(name)
        title = journal_reader.read_toon(lesson.experiment_file.read_text())["title"]
        assert words in title
        assert lesson.shop_build["build"] in title
    payday = manifest.lesson("payday-failover").experiment_file.read_text()
    assert words not in journal_reader.read_toon(payday)["title"]


@pytest.mark.parametrize(
    "field,words,change",
    [
        (
            "predict",
            "a read lesson asks its questions, so it has no predict",
            lambda lesson, folder: lesson.update(
                predict=copy.deepcopy(lesson["questions"][0])
            ),
        ),
        (
            "slo",
            "a read lesson runs nothing, so it reads no SLO",
            lambda lesson, folder: lesson.update(slo="shop"),
        ),
        (
            "auditor",
            "a read lesson shows no auditor reading: its questions say it",
            lambda lesson, folder: lesson.update(auditor="An auditor reads it."),
        ),
    ],
    ids=["predict", "slo", "auditor"],
)
def test_a_read_lesson_of_this_lab_asks_its_questions_and_nothing_more(
    tmp_path, field, words, change
):
    refused = broken(tmp_path, change, index=EVIDENCE_PLACE)
    assert f"lessons[{EVIDENCE_PLACE}].{field}" in refused.fields
    assert words in str(refused)


def test_a_read_lesson_with_a_forecast_is_refused(tmp_path):
    def forecast(lesson: dict, folder: Path) -> None:
        lesson["forecast"] = [{"expected_outcome": "recovered", "rationale": "A."}]

    refused = broken(tmp_path, forecast, index=EVIDENCE_PLACE)
    assert f"lessons[{EVIDENCE_PLACE}].forecast" in refused.fields
    assert "only a GameDay lesson has a forecast" in str(refused)


def test_a_run_lesson_with_no_prediction_is_refused(tmp_path):
    refused = broken(tmp_path, lambda lesson, folder: lesson.pop("predict"))
    assert "lessons[0].predict" in refused.fields
    assert "a run lesson of this lab asks for a prediction first" in str(refused)


def test_a_wait_for_the_build_of_the_shop_fails_as_the_switch_it_was_part_of():
    """The helper switched the build and waited for it in one action. Now a
    send switches it and a wait_until waits: the wait is an action too, so a
    shop that does not switch fails the fault as before and is no finding
    about the shop."""
    waits = []
    for path in sorted((LESSONS.parent / "experiments").glob("*.toon")):
        experiment = journal_reader.read_toon(path.read_text())
        for step in experiment.get("method") or []:
            if step["name"].startswith("the-shop-runs-build-"):
                waits.append((path.name, step["name"], step["activity_type"]))
    assert waits == [
        ("gameday-fallback.toon", "the-shop-runs-build-1.5.0", "action"),
        ("gameday-payday.toon", "the-shop-runs-build-1.0.0", "action"),
    ]
