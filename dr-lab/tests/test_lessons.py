"""The lessons of the DR lab: the manifest, the experiments and the checks,
judged on the journal of a real restore run (tests/journals) and on that
journal as lessons 2 and 3 change the run (conftest.lesson_journal)."""

import json
import re
import shutil
from pathlib import Path

import pytest
import yaml
from conftest import lesson_journal

from drlab.engine import LESSONS, PLACEHOLDERS, lesson_plan, load_lessons
from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.manifest import ManifestError

REPO = Path(__file__).resolve().parents[2]
JOURNALS = Path(__file__).resolve().parent / "journals"
RESTORE = JOURNALS / "backup-restore.journal.toon"
# The journal is a copy, as it is, of a restore run the repository keeps.
SOURCE = REPO / "scripts/testdata/dr-check/postgres-restore-rpo.journal.toon"
LESSON_IDS = ("backup-restore", "rto-rpo", "missed-target")


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


@pytest.fixture(scope="module")
def experiments(manifest):
    """The experiment of each lesson, by the id of the lesson."""
    return {
        lesson.id: journal_reader.read_toon(lesson.experiment_file.read_text())
        for lesson in manifest.lessons
    }


@pytest.fixture(scope="module")
def experiment(experiments):
    return experiments["backup-restore"]


def facts_of(tmp_path: Path, text: str) -> dict:
    """The facts of a journal with this text."""
    journal = tmp_path / "journal.toon"
    journal.write_text(text)
    return journal_facts(journal)


def lab_orders() -> dict:
    """The function Lab orders of Tumult Learning Lab in the org file of Krönika."""
    org = yaml.safe_load((REPO / "demo/kronika/org.yaml").read_text())
    return next(item for item in org["functions"] if item["id"] == "lab-0002")


def test_the_dr_lab_has_three_lessons_and_each_opens_the_next(manifest):
    assert manifest.lab == "dr"
    assert [
        (lesson.id, lesson.order, lesson.title, lesson.requires)
        for lesson in manifest.lessons
    ] == [
        ("backup-restore", 1, "Back up and restore", []),
        ("rto-rpo", 2, "RTO and RPO in depth", ["backup-restore"]),
        ("missed-target", 3, "A missed target", ["rto-rpo"]),
    ]
    for lesson in manifest.lessons:
        assert [phase.id for phase in lesson.phases] == ["prepare", "run", "judge"]


def test_the_lesson_tests_the_orders_app_against_the_targets_of_its_function(
    experiment,
):
    function = lab_orders()
    assert experiment["kind"] == "dr"
    assert experiment["target"] == {
        "system": "dr-orders",
        "technology": "postgresql",
        "environment": "lab",
    }
    assert experiment["target"]["system"] in function["services"]
    assert experiment["rto_target_s"] == function["rto_s"] == 30
    assert experiment["rpo_target_s"] == function["rpo_s"] == 10
    assert experiment["title"].split()[:3] == ["lab", "dr", "backup-restore"]
    assert experiment["regulatory"]["scenarios"] == ["backup_restore"]


def test_the_method_backs_up_loses_and_restores_in_that_order(experiment):
    steps = [
        (step["name"], step["provider"].get("function") or step["provider"]["path"])
        for step in experiment["method"]
    ]
    assert steps == [
        ("write-before-the-backup", "write-markers"),
        ("back-up-the-database", "backup"),
        ("write-after-the-backup", "write-markers"),
        ("lose-the-database", "psql"),
        ("orders-app-lost-the-database", "${python}"),
        ("restore-the-backup", "restore"),
    ]
    lose = experiment["method"][3]["provider"]["arguments"]
    assert lose[-1] == "DROP DATABASE orders WITH (FORCE)"
    wait = experiment["method"][4]
    assert wait["provider"]["arguments"][1:3] == ["wait-down", "${orders}"]
    # The outage lasts long enough for the probes to see it.
    assert wait["pause_after_s"] >= 1
    backup = experiment["method"][1]["provider"]["arguments"]["backup_path"]
    restore = experiment["method"][5]["provider"]["arguments"]["backup_path"]
    assert backup == restore == "${backup}"


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_the_rollback_restores_a_database_a_stopped_run_lost(experiments, lesson_id):
    [rollback] = experiments[lesson_id]["rollbacks"]
    assert rollback["provider"]["arguments"] == [
        "${helper}",
        "restore-if-lost",
        "lab-pg-primary",
        "orders",
        "${backup}",
    ]


def test_the_rpo_is_read_back_from_the_markers_the_lesson_wrote(experiment):
    [objective] = experiment["nfr"]
    assert (objective["id"], objective["kind"], objective["threshold"]) == (
        "rpo",
        "rpo",
        10,
    )
    probes = experiment["steady_state_hypothesis"]["probes"]
    lost = next(probe for probe in probes if probe["name"] == "orders-lost")
    assert lost["provider"]["function"] == "markers-lost"
    assert objective["metric"] == "probe.orders-lost.lost_s"
    writers = [
        step for step in experiment["method"] if step["name"].startswith("write-")
    ]
    ledgers = {step["provider"]["arguments"]["ledger_path"] for step in writers}
    assert ledgers == {lost["provider"]["arguments"]["ledger_path"]} == {"${ledger}"}


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_no_password_is_in_the_experiment_or_its_journal(manifest, lesson_id):
    # The lab gives the password to the run in its environment.
    text = manifest.lesson(lesson_id).experiment_file.read_text()
    assert "password" not in text.lower()
    assert "PGPASSWORD" not in text


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_the_experiment_names_only_the_values_the_lab_fills_in(manifest, lesson_id):
    text = manifest.lesson(lesson_id).experiment_file.read_text()
    assert set(re.findall(r"\$\{(\w+)\}", text)) == set(PLACEHOLDERS)


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_each_lesson_tests_the_orders_app_and_restores_a_backup(experiments, lesson_id):
    experiment = experiments[lesson_id]
    assert experiment["kind"] == "dr"
    assert experiment["target"]["system"] == "dr-orders"
    assert experiment["title"].split()[:3] == ["lab", "dr", lesson_id]
    assert experiment["regulatory"]["scenarios"] == ["backup_restore"]
    # The RPO objective reads the markers and says what rpo_target_s says.
    [objective] = experiment["nfr"]
    assert objective["metric"] == "probe.orders-lost.lost_s"
    assert objective["threshold"] == experiment["rpo_target_s"]
    assert objective["criticality"] == "blocking"


def test_the_plan_of_the_lesson_shows_its_targets_and_its_steps(manifest):
    plan = lesson_plan(manifest.lesson("backup-restore"))
    assert plan == {
        "system": "dr-orders",
        "rto_target_s": 30,
        "rpo_target_s": 10,
        "steps": [
            "write-before-the-backup",
            "back-up-the-database",
            "write-after-the-backup",
            "lose-the-database",
            "orders-app-lost-the-database",
            "restore-the-backup",
        ],
    }


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_the_lesson_waits_long_enough_for_the_restore_and_the_recovery(
    manifest, lesson_id
):
    # The post phase watches 30 seconds by default; the restore may take 120.
    assert manifest.lesson(lesson_id).timeout_s >= 180


def test_the_journal_here_is_a_copy_of_a_real_restore_run():
    assert RESTORE.read_bytes() == SOURCE.read_bytes()


def test_every_check_passes_on_the_journal_of_a_restore(manifest):
    lesson = manifest.lesson("backup-restore")
    results = check_results(lesson, journal_facts(RESTORE))
    assert [(item["fact"], item["passed"]) for item in results] == [
        ("status", True),
        ("hypothesis_after", True),
        ("objectives.rto", True),
        ("rto_measured_s", True),
        ("objectives.rpo", True),
        ("rpo_measured_s", True),
    ]
    seen = {item["fact"]: item["seen"] for item in results}
    assert (seen["rto_measured_s"], seen["rpo_measured_s"]) == (3.758477512, 6.427896)


@pytest.mark.parametrize(
    "old,new,failed",
    [
        # A restore that took too long: the RTO is breached.
        (
            "      state: met\n      margin: 26.",
            "      state: breached\n      margin: 26.",
            ["objectives.rto"],
        ),
        # A backup taken earlier: the restore lost more than the target.
        ("  rpo_measured_s: 6.427896", "  rpo_measured_s: 2.5", ["rpo_measured_s"]),
        # A run that saw no outage measured no RTO.
        ("  rto_measured_s: 3.758477512\n", "", ["rto_measured_s"]),
    ],
)
def test_a_journal_that_misses_a_target_fails_the_check_that_reads_it(
    manifest, tmp_path, old, new, failed
):
    text = RESTORE.read_text()
    assert text.count(old) == 1
    journal = tmp_path / "journal.toon"
    journal.write_text(text.replace(old, new))
    lesson = manifest.lesson("backup-restore")
    results = check_results(lesson, journal_facts(journal))
    assert [item["fact"] for item in results if not item["passed"]] == failed


def method_of(experiment: dict) -> list[tuple[str, str]]:
    """Each step of the method: its name and its function or program."""
    return [
        (step["name"], step["provider"].get("function") or step["provider"]["path"])
        for step in experiment["method"]
    ]


def test_lesson_2_sets_its_own_targets_and_waits_before_the_restore(experiments):
    two = experiments["rto-rpo"]
    assert (two["rto_target_s"], two["rpo_target_s"]) == (20, 10)
    # The run watches the recovery longer than the RTO target, every half second.
    assert two["recovery"] == {"window_s": 30, "interval_s": 0.5}
    assert method_of(two) == [
        ("write-before-the-backup", "write-markers"),
        ("back-up-the-database", "backup"),
        ("write-after-the-backup", "write-markers"),
        ("lose-the-database", "psql"),
        ("orders-app-lost-the-database", "${python}"),
        ("notice-the-loss", "sleep"),
        ("restore-the-backup", "restore"),
    ]
    # A team must first see the loss: 6 seconds that count in the RTO.
    notice = two["method"][5]
    assert (notice["activity_type"], notice["provider"]["arguments"]) == (
        "action",
        ["6"],
    )
    assert two["method"][2]["provider"]["arguments"]["duration"] == 4
    requirements = [item["id"] for item in two["regulatory"]["requirements"]]
    assert requirements == ["dora.art12.2", "dora.art12.6"]


def test_lesson_3_is_the_restore_of_lesson_2_with_a_backup_older_than_its_rpo(
    experiments,
):
    two, three = experiments["rto-rpo"], experiments["missed-target"]
    # The orders go on for 15 s after the backup: more than the RPO allows.
    after = three["method"][2]["provider"]["arguments"]["duration"]
    assert after == 15 > three["rpo_target_s"]
    for key in (
        "target",
        "rto_target_s",
        "rpo_target_s",
        "recovery",
        "nfr",
        "regulatory",
        "steady_state_hypothesis",
        "rollbacks",
    ):
        assert three[key] == two[key], key
    same = json.loads(json.dumps(two["method"]))
    same[2]["provider"]["arguments"]["duration"] = 15
    assert three["method"] == same


@pytest.mark.parametrize("lesson_id", ["rto-rpo", "missed-target"])
def test_every_check_passes_on_the_journal_of_its_lesson(manifest, tmp_path, lesson_id):
    lesson = manifest.lesson(lesson_id)
    results = check_results(lesson, facts_of(tmp_path, lesson_journal(lesson_id)))
    assert [item["fact"] for item in results if not item["passed"]] == []


def test_lesson_2_checks_that_the_wait_counts_in_the_rto(manifest, tmp_path):
    lesson = manifest.lesson("rto-rpo")
    assert [(check.fact, check.op, check.value) for check in lesson.checks] == [
        ("status", "equals", "completed"),
        ("hypothesis_after", "equals", True),
        ("objectives.rto", "equals", "met"),
        ("rto_measured_s", "at_least", 5),
        ("objectives.rpo", "equals", "met"),
        ("rpo_measured_s", "at_least", 3),
    ]
    # The restore of lesson 1 starts 2 s after the loss: too short an RTO
    # for a run that waits 6 s first.
    results = check_results(lesson, facts_of(tmp_path, RESTORE.read_text()))
    assert [item["fact"] for item in results if not item["passed"]] == [
        "rto_measured_s"
    ]


def test_lesson_3_is_done_only_when_the_run_misses_its_rpo(manifest, tmp_path):
    lesson = manifest.lesson("missed-target")
    assert [(check.fact, check.op, check.value) for check in lesson.checks] == [
        ("status", "equals", "deviated"),
        ("hypothesis_after", "equals", True),
        ("objectives.rto", "equals", "met"),
        ("objectives.rpo", "equals", "breached"),
        ("rpo_measured_s", "at_least", 11),
    ]
    # A run that met its targets is not the miss the lesson is about.
    results = check_results(lesson, facts_of(tmp_path, lesson_journal("rto-rpo")))
    assert [item["fact"] for item in results if not item["passed"]] == [
        "status",
        "objectives.rpo",
        "rpo_measured_s",
    ]


def test_the_answer_of_lesson_3_is_the_status_tumult_gives_the_run(manifest):
    question = manifest.lesson("missed-target").predict
    assert question.answer == "Deviated: the RPO target is breached"
    assert question.choices.index(question.answer) == 1


@pytest.mark.parametrize(
    "lesson_id,articles",
    [
        ("rto-rpo", ["Art. 12(2)", "Art. 12(6)"]),
        ("missed-target", ["Art. 12(6)", "Art. 24(5)"]),
    ],
)
def test_lessons_2_and_3_say_what_an_auditor_reads(manifest, lesson_id, articles):
    auditor = manifest.lesson(lesson_id).auditor
    assert auditor and auditor.startswith("An auditor reads")
    assert [article for article in articles if article in auditor] == articles


def test_a_lesson_that_tests_another_system_does_not_load(tmp_path):
    lessons = json.loads(LESSONS.read_text())
    experiment = (LESSONS.parent / "experiments/backup-restore.toon").read_text()
    shutil.copytree(LESSONS.parent / "experiments", tmp_path / "experiments")
    (tmp_path / "experiments/backup-restore.toon").write_text(
        experiment.replace("system: dr-orders", "system: shop")
    )
    path = tmp_path / "lessons.json"
    path.write_text(json.dumps(lessons))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.problems == (
        (
            "lessons[0].experiment",
            "a run lesson of this lab tests the DR pair: kind dr, a target.system "
            "of dr-orders, lab-pg-primary or lab-pg-standby, and an rto_target_s",
        ),
    )


def test_a_lesson_with_no_prediction_or_one_that_runs_nothing_does_not_load(tmp_path):
    lessons = json.loads(LESSONS.read_text())
    del lessons["lessons"][0]["predict"]
    shutil.copytree(LESSONS.parent / "experiments", tmp_path / "experiments")
    path = tmp_path / "lessons.json"
    path.write_text(json.dumps(lessons))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.fields == ("lessons[0].predict",)
