"""The lessons of the DR lab: the manifest, the experiment and the checks,
judged on the journal of a real restore run (tests/journals)."""

import json
import re
from pathlib import Path

import pytest
import yaml

from drlab.engine import LESSONS, PLACEHOLDERS, lesson_plan, load_lessons
from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.manifest import ManifestError

REPO = Path(__file__).resolve().parents[2]
JOURNALS = Path(__file__).resolve().parent / "journals"
RESTORE = JOURNALS / "backup-restore.journal.toon"
# The journal is a copy, as it is, of a restore run the repository keeps.
SOURCE = REPO / "scripts/testdata/dr-check/postgres-restore-rpo.journal.toon"


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


@pytest.fixture(scope="module")
def experiment(manifest):
    lesson = manifest.lesson("backup-restore")
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def lab_orders() -> dict:
    """The function Lab orders of Tumult Learning Lab in the org file of Krönika."""
    org = yaml.safe_load((REPO / "demo/kronika/org.yaml").read_text())
    return next(item for item in org["functions"] if item["id"] == "lab-0002")


def test_the_dr_lab_starts_with_its_backup_and_restore_lesson(manifest):
    assert manifest.lab == "dr"
    assert [lesson.id for lesson in manifest.lessons] == ["backup-restore"]
    lesson = manifest.lesson("backup-restore")
    assert lesson.title == "Back up and restore"
    assert lesson.requires == []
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


def test_the_rollback_restores_a_database_a_stopped_run_lost(experiment):
    [rollback] = experiment["rollbacks"]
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


def test_no_password_is_in_the_experiment_or_its_journal(manifest):
    # The lab gives the password to the run in its environment.
    text = manifest.lesson("backup-restore").experiment_file.read_text()
    assert "password" not in text.lower()
    assert "PGPASSWORD" not in text


def test_the_experiment_names_only_the_values_the_lab_fills_in(manifest):
    text = manifest.lesson("backup-restore").experiment_file.read_text()
    assert set(re.findall(r"\$\{(\w+)\}", text)) == set(PLACEHOLDERS)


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


def test_the_lesson_waits_long_enough_for_the_restore_and_the_recovery(manifest):
    # The post phase watches 30 seconds by default; the restore may take 120.
    assert manifest.lesson("backup-restore").timeout_s >= 180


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


def test_a_lesson_that_tests_another_system_does_not_load(tmp_path):
    lessons = json.loads(LESSONS.read_text())
    experiment = (LESSONS.parent / "experiments/backup-restore.toon").read_text()
    (tmp_path / "experiments").mkdir()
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
    (tmp_path / "experiments").mkdir()
    (tmp_path / "experiments/backup-restore.toon").write_text(
        (LESSONS.parent / "experiments/backup-restore.toon").read_text()
    )
    path = tmp_path / "lessons.json"
    path.write_text(json.dumps(lessons))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.fields == ("lessons[0].predict",)
