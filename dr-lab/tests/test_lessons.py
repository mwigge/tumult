"""The lessons of the DR lab: the manifest, the experiments and the checks,
judged on the journal of a real restore run (tests/journals), on that
journal as lessons 2 and 3 change the run, and on the journals of the
switch lessons 4 and 5 (conftest.lesson_journal)."""

import json
import re
import shutil
from pathlib import Path

import pytest
import yaml
from conftest import changed, lesson_journal

from drlab.engine import LESSONS, PLACEHOLDERS, lesson_plan, load_lessons
from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.manifest import ManifestError
from labkit.table import load_table

REPO = Path(__file__).resolve().parents[2]
JOURNALS = Path(__file__).resolve().parent / "journals"
RESTORE = JOURNALS / "backup-restore.journal.toon"
# The journal is a copy, as it is, of a restore run the repository keeps.
SOURCE = REPO / "scripts/testdata/dr-check/postgres-restore-rpo.journal.toon"
TABLE = REPO / "labs/labs.json"
LESSON_IDS = ("backup-restore", "rto-rpo", "missed-target")
# The lessons that move the primary role to the standby.
SWITCH_IDS = ("switchover", "failover")
ALL_IDS = LESSON_IDS + SWITCH_IDS
NEW_PRIMARY = "lab-pg-standby:5432"
# Lesson 6 runs no experiment: the learner restores the backup by hand.
DRILL_ID = "manual-drill"
# Lesson 7 runs none either: the learner reads Krönika and plans a fix.
AUDITOR_ID = "auditor"


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


@pytest.fixture(scope="module")
def experiments(manifest):
    """The experiment of each lesson, by the id of the lesson."""
    return {
        lesson.id: journal_reader.read_toon(lesson.experiment_file.read_text())
        for lesson in manifest.lessons
        if lesson.kind == "run"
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


def test_the_dr_lab_lists_seven_lessons_from_back_up_and_restore_to_read_it_like_an_auditor(
    manifest,
):
    assert manifest.lab == "dr"
    assert [
        (lesson.id, lesson.order, lesson.title, lesson.kind, lesson.requires)
        for lesson in manifest.lessons
    ] == [
        ("backup-restore", 1, "Back up and restore", "run", []),
        ("rto-rpo", 2, "RTO and RPO in depth", "run", ["backup-restore"]),
        ("missed-target", 3, "A missed target", "run", ["rto-rpo"]),
        ("switchover", 4, "A planned switchover", "run", ["missed-target"]),
        ("failover", 5, "A failover after a crash", "run", ["switchover"]),
        (DRILL_ID, 6, "A drill by hand", "read", ["failover"]),
        (AUDITOR_ID, 7, "Read it like an auditor", "read", [DRILL_ID]),
    ]
    for lesson in manifest.lessons[:5]:
        assert [phase.id for phase in lesson.phases] == ["prepare", "run", "judge"]


def lab_lei() -> str:
    """The LEI of Tumult Learning Lab in the org file of Krönika."""
    org = yaml.safe_load((REPO / "demo/kronika/org.yaml").read_text())
    return next(
        item["lei"]
        for item in org["legal_entities"]
        if item["name"] == "Tumult Learning Lab"
    )


def test_lesson_7_plans_the_fix_of_the_target_lesson_3_missed(manifest, experiments):
    lesson = manifest.lesson(AUDITOR_ID)
    assert lesson.predict is None and lesson.drill is None
    plan = lesson.plan
    assert plan.fixes == "missed-target"
    # The fix is a restore of the orders app again, held to the targets the
    # run of lesson 3 missed, for the function the orders app serves.
    assert plan.exercise_type == "restore"
    assert plan.function == lab_orders()["id"]
    missed = experiments["missed-target"]
    assert (plan.rto_target_s, plan.rpo_target_s) == (
        missed["rto_target_s"],
        missed["rpo_target_s"],
    )
    assert plan.due_in_days.model_dump() == {"min": 1, "max": 90, "default": 30}
    assert "Art. 24(5)" in lesson.auditor


def test_lesson_7_links_to_the_dr_page_the_dora_view_the_record_and_the_plans(
    manifest,
):
    reading = manifest.lesson(AUDITOR_ID).reading
    assert [item.kronika for item in reading] == [
        "/dr?target=dr-orders&environment=lab",
        f"/scores?view=dora&lei={lab_lei()}",
        "/manual?tab=records&target=dr-orders&environment=lab",
        "/manual?tab=plans&target=dr-orders&environment=lab",
    ]


def test_each_answer_of_lesson_7_is_checked_against_the_api_of_kronika(manifest):
    questions = {item.id: item for item in manifest.lesson(AUDITOR_ID).questions}
    assert sorted(questions) == [
        "drill-record",
        "failed-test",
        "missed-test",
        "open-finding",
        "what-closes",
        "which-function",
    ]
    # tumult-api/tests/api/dr_lab_evidence.rs stores what lessons 1 to 6
    # send to Krönika and reads each answer of this manifest against it.
    api_test = (REPO / "tumult-api/tests/api/dr_lab_evidence.rs").read_text()
    for question_id in questions:
        assert f'auditor_answer("{question_id}")' in api_test, question_id


def test_the_drill_restores_the_backup_into_a_check_database_against_the_rto_of_its_function(
    manifest,
):
    drill = manifest.lesson(DRILL_ID)
    assert drill.predict is None and drill.experiment is None
    assert drill.drill.database == "orders_check"
    # The planned RTO of the drill is the one Lab orders is held to.
    assert drill.drill.rto_target_s == lab_orders()["rto_s"] == 30
    # A restore that a person does and another person verifies counts as a
    # test of backup and restore, for the scenario of a backup restore.
    assert drill.drill.cites == ["dora.art12.2"]
    assert drill.drill.scenarios == ["backup_restore"]
    assert "Art. 12(2)" in drill.auditor
    assert [item.kronika for item in drill.reading] == [
        "/manual?tab=records",
        "/dr?target=dr-orders&environment=lab",
    ]


def test_the_questions_of_the_drill_ask_who_verifies_and_what_counts(manifest):
    questions = {item.id: item for item in manifest.lesson(DRILL_ID).questions}
    assert sorted(questions) == ["what-counts", "who-verifies"]
    assert questions["who-verifies"].answer == (
        "Another user with the role approver, such as reviewer"
    )
    assert questions["what-counts"].answer == (
        "Once another person verified the record"
    )


def drill_manifest(tmp_path: Path, place: int = 5, **changes) -> Path:
    """The lessons of the lab with the lesson at `place`, the drill by
    default, changed as `changes` say: a value of None takes the field out."""
    lessons = json.loads(LESSONS.read_text())
    drill = lessons["lessons"][place]
    for name, value in changes.items():
        if value is None:
            drill.pop(name, None)
        else:
            drill[name] = value
    shutil.copytree(LESSONS.parent / "experiments", tmp_path / "experiments")
    path = tmp_path / "lessons.json"
    path.write_text(json.dumps(lessons))
    return path


PREDICT = {
    "id": "p",
    "prompt": "Why?",
    "choices": ["a", "b"],
    "answer": "a",
    "explain": "Because.",
}


@pytest.mark.parametrize(
    "place,changes,field,reason",
    [
        (
            5,
            {"drill": None},
            "lessons[5].drill",
            "a lesson of this lab with no run is a drill by hand or the plan "
            "of a fix: it needs a drill or a plan",
        ),
        (
            6,
            {"plan": None},
            "lessons[6].drill",
            "a lesson of this lab with no run is a drill by hand or the plan "
            "of a fix: it needs a drill or a plan",
        ),
        (
            5,
            {"predict": PREDICT},
            "lessons[5].predict",
            "a lesson with no run asks no prediction: its questions come after it",
        ),
        (
            6,
            {"predict": PREDICT},
            "lessons[6].predict",
            "a lesson with no run asks no prediction: its questions come after it",
        ),
    ],
)
def test_a_lesson_with_no_run_that_is_no_drill_or_plan_does_not_load(
    tmp_path, place, changes, field, reason
):
    with pytest.raises(ManifestError) as refused:
        load_lessons(drill_manifest(tmp_path, place, **changes))
    assert refused.value.problems == ((field, reason),)


def test_a_lesson_with_a_drill_and_a_plan_does_not_load(tmp_path):
    plan = json.loads(LESSONS.read_text())["lessons"][6]["plan"]
    with pytest.raises(ManifestError) as refused:
        load_lessons(drill_manifest(tmp_path, plan=plan))
    assert refused.value.problems == (
        (
            "lessons[5].plan",
            "a lesson with no run has a drill by hand or the plan of a fix, not both",
        ),
    )


@pytest.mark.parametrize(
    "fixes,reason",
    [
        ("nobody", "there is no lesson nobody"),
        (
            DRILL_ID,
            "manual-drill runs no experiment: a plan fixes what the run of a "
            "lesson before it missed",
        ),
        (
            AUDITOR_ID,
            "auditor runs no experiment: a plan fixes what the run of a lesson "
            "before it missed",
        ),
    ],
)
def test_a_plan_that_fixes_no_run_of_a_lesson_before_it_does_not_load(
    tmp_path, fixes, reason
):
    plan = json.loads(LESSONS.read_text())["lessons"][6]["plan"]
    path = drill_manifest(tmp_path, 6, plan=plan | {"fixes": fixes})
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.problems == (("lessons[6].plan.fixes", reason),)


def test_a_plan_that_fixes_a_lesson_after_it_does_not_load(tmp_path):
    lessons = json.loads(LESSONS.read_text())
    # The failover comes last, after the plan, and the drill needs the
    # switchover only, so each lesson still needs lessons before it.
    lessons["lessons"][4]["order"] = 8
    lessons["lessons"][5]["requires"] = ["switchover"]
    lessons["lessons"][6]["plan"]["fixes"] = "failover"
    shutil.copytree(LESSONS.parent / "experiments", tmp_path / "experiments")
    path = tmp_path / "lessons.json"
    path.write_text(json.dumps(lessons))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.problems == (
        (
            "lessons[6].plan.fixes",
            "failover comes after this lesson: a plan fixes a lesson before it",
        ),
    )


def test_a_plan_due_today_or_with_a_day_out_of_its_range_does_not_load(tmp_path):
    plan = json.loads(LESSONS.read_text())["lessons"][6]["plan"]
    days = {"min": 0, "max": 90, "default": 30}
    path = drill_manifest(tmp_path, 6, plan=plan | {"due_in_days": days})
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.problems == (
        ("lessons[6].plan.due_in_days.min", "a plan is due one day from now or later"),
    )
    days = {"min": 1, "max": 90, "default": 120}
    path = drill_manifest(tmp_path / "late", 6, plan=plan | {"due_in_days": days})
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.fields == ("lessons[6].plan.due_in_days.default",)


def test_a_run_lesson_with_a_plan_does_not_load(tmp_path):
    plan = json.loads(LESSONS.read_text())["lessons"][6]["plan"]
    path = drill_manifest(tmp_path, 2, plan=plan)
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.problems == (
        ("lessons[2].plan", "a run lesson runs Tumult: it has no plan of a fix"),
    )


def test_a_drill_that_would_restore_into_the_orders_database_does_not_load(tmp_path):
    drill = json.loads(LESSONS.read_text())["lessons"][5]["drill"]
    path = drill_manifest(tmp_path, drill=drill | {"database": "orders"})
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.problems == (
        (
            "lessons[5].drill.database",
            "the drill restores into a check database, never into orders",
        ),
    )


def test_a_run_lesson_with_a_drill_does_not_load(tmp_path):
    lessons = json.loads(LESSONS.read_text())
    lessons["lessons"][0]["drill"] = lessons["lessons"][5]["drill"]
    shutil.copytree(LESSONS.parent / "experiments", tmp_path / "experiments")
    path = tmp_path / "lessons.json"
    path.write_text(json.dumps(lessons))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.problems == (
        ("lessons[0].drill", "a run lesson runs Tumult: it has no drill by hand"),
    )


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
        ("lose-the-database", "drop-database"),
        ("orders-app-lost-the-database", "wait_until"),
        ("restore-the-backup", "restore"),
    ]
    # The drop of the old psql line, by the tool of Tumult: the same server,
    # database and FORCE, and no SQL of the step.
    lose = experiment["method"][3]["provider"]
    assert (lose["type"], lose["plugin"], lose["timeout_s"]) == (
        "script",
        "tumult-db-postgres",
        30.0,
    )
    assert lose["arguments"] == {
        "pg_host": "lab-pg-primary",
        "pg_user": "postgres",
        "pg_database": "orders",
        "confirm": True,
        "force": True,
    }
    wait = experiment["method"][4]
    assert wait["provider"]["arguments"]["url"] == "${orders}/health"
    assert wait["provider"]["arguments"]["expect_status"] == 503
    # The outage lasts long enough for the probes to see it.
    assert wait["pause_after_s"] >= 1
    backup = experiment["method"][1]["provider"]["arguments"]["backup_path"]
    restore = experiment["method"][5]["provider"]["arguments"]["backup_path"]
    assert backup == restore == "${backup}"


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_a_lesson_that_loses_the_database_leaves_the_restore_of_a_stopped_run_to_the_lab(
    experiments, lesson_id
):
    # The lab restores a lost database after each run that did not complete
    # (DrLab._repair), so the experiment runs only the tools Tumult provides.
    assert experiments[lesson_id]["rollbacks"] == []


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


@pytest.mark.parametrize("lesson_id", ALL_IDS)
def test_no_password_or_control_token_is_in_the_experiment_or_its_journal(
    manifest, lesson_id
):
    # The lab gives the password and the control token of the pair to the
    # run in its environment.
    text = manifest.lesson(lesson_id).experiment_file.read_text()
    assert "password" not in text.lower()
    assert "PGPASSWORD" not in text
    assert "8008" not in text
    # Tumult reads the control token from the environment of the run and
    # puts it in the header of a request to the pair alone.
    experiment = journal_reader.read_toon(text)
    named = {"lab": {"control_token": {"type": "env", "key": "LAB_CONTROL_TOKEN"}}}
    assert experiment.get("secrets", named) == named
    rest = text.replace("${secrets.lab.control_token}", "")
    rest = rest.replace("control_token:", "").replace("LAB_CONTROL_TOKEN", "")
    assert "token" not in rest.lower()


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_the_experiment_names_only_the_values_the_lab_fills_in(manifest, lesson_id):
    text = manifest.lesson(lesson_id).experiment_file.read_text()
    assert set(re.findall(r"\$\{(\w+)\}", text)) == {"orders", "ledger", "backup"}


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
        ("lose-the-database", "drop-database"),
        ("orders-app-lost-the-database", "wait_until"),
        ("notice-the-loss", "hold"),
        ("restore-the-backup", "restore"),
    ]
    # A team must first see the loss: 6 seconds that count in the RTO.
    notice = two["method"][5]
    assert (notice["activity_type"], notice["provider"]["arguments"]) == (
        "action",
        {"seconds": 6},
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
    assert refused.value.problems == (
        ("lessons[0].predict", "a run lesson asks for a prediction before its run"),
    )


def step_named(experiment: dict, name: str) -> dict:
    return next(step for step in experiment["method"] if step["name"] == name)


def test_the_switchover_stops_the_primary_as_planned_then_promotes_the_standby(
    experiments,
):
    four = experiments["switchover"]
    assert method_of(four) == [
        ("write-before-the-switchover", "write-markers"),
        ("stop-the-primary", "send"),
        ("orders-app-lost-the-primary", "wait_until"),
        ("promote-the-standby", "promote-replica"),
        ("orders-app-writes-to-the-standby", "wait_until"),
    ]
    writes = step_named(four, "write-before-the-switchover")["provider"]["arguments"]
    assert (writes["pg_host"], writes["ledger_path"]) == ("lab-pg-primary", "${ledger}")
    # A fast stop: the primary sends the last of its changes to the standby.
    stop = step_named(four, "stop-the-primary")["provider"]["arguments"]
    assert (stop["url"], stop["json"]) == ("${pg_primary}/stop", {"mode": "fast"})
    assert stop["headers"] == {"authorization": "Bearer ${secrets.lab.control_token}"}


def test_the_failover_pauses_the_copy_writes_then_crashes_the_primary(experiments):
    five = experiments["failover"]
    assert method_of(five) == [
        ("write-before-the-pause", "write-markers"),
        ("pause-the-copy-to-the-standby", "send"),
        ("write-while-the-standby-is-behind", "write-markers"),
        ("crash-the-primary", "send"),
        ("orders-app-lost-the-primary", "wait_until"),
        ("promote-the-standby", "promote-replica"),
        ("orders-app-writes-to-the-standby", "wait_until"),
    ]
    pause = step_named(five, "pause-the-copy-to-the-standby")["provider"]
    assert (pause["arguments"]["url"], pause["arguments"]["json"]) == (
        "${pg_standby}/pause",
        {},
    )
    behind = step_named(five, "write-while-the-standby-is-behind")["provider"]
    assert behind["arguments"]["pg_host"] == "lab-pg-primary"
    assert behind["arguments"]["duration"] == 4
    crash = step_named(five, "crash-the-primary")["provider"]["arguments"]
    assert (crash["url"], crash["json"]) == ("${pg_primary}/stop", {"mode": "kill"})


@pytest.mark.parametrize("lesson_id", SWITCH_IDS)
def test_a_switch_lesson_promotes_the_standby_once_the_old_primary_is_down(
    experiments, lesson_id
):
    experiment = experiments[lesson_id]
    lost = step_named(experiment, "orders-app-lost-the-primary")
    assert lost["provider"]["arguments"] == {
        "url": "${orders}/health",
        "expect_status": 503,
        "interval_s": 0.5,
        "deadline_s": 10,
        "timeout_s": 3,
    }
    assert lost["tolerance"] == {"type": "regex", "pattern": '"status":503\\b'}
    # The outage lasts long enough for the reads of the RTO clock to see it.
    assert lost["pause_after_s"] >= 2
    promote = step_named(experiment, "promote-the-standby")["provider"]
    assert promote["plugin"] == "tumult-db-postgres"
    assert promote["arguments"] == {"pg_host": "lab-pg-standby", "pg_user": "postgres"}
    follows = step_named(experiment, "orders-app-writes-to-the-standby")
    assert follows["provider"]["arguments"] == {
        "url": "${orders}/health",
        "expect_status": 200,
        "body_regex": '"server":\\s*"',
        "interval_s": 0.5,
        "deadline_s": 30,
        "timeout_s": 3,
    }
    assert follows["tolerance"] == {
        "type": "regex",
        "pattern": r'server\\":\s*\\"lab-pg-standby:5432\\"',
    }
    # Never start the old primary again in the run: two servers would take
    # writes. The hooks after the run put the pair back.
    text = json.dumps(experiment["method"])
    assert "start" not in text
    assert experiment["rollbacks"] == []


@pytest.mark.parametrize("lesson_id", SWITCH_IDS)
def test_a_switch_lesson_reads_the_rpo_from_the_standby(experiments, lesson_id):
    experiment = experiments[lesson_id]
    function = lab_orders()
    assert experiment["title"].split()[:3] == ["lab", "dr", lesson_id]
    assert experiment["target"] == {
        "system": "dr-orders",
        "technology": "postgresql",
        "environment": "lab",
    }
    assert experiment["rto_target_s"] == function["rto_s"] == 30
    assert experiment["rpo_target_s"] == function["rpo_s"] == 10
    assert experiment["recovery"] == {"window_s": 30, "interval_s": 0.5}
    probes = experiment["steady_state_hypothesis"]["probes"]
    assert [probe["name"] for probe in probes] == ["orders-app", "orders-lost"]
    # What the standby holds of the markers is what a move to it keeps.
    lost = probes[1]["provider"]
    assert (lost["function"], lost["arguments"]["pg_host"]) == (
        "markers-lost",
        "lab-pg-standby",
    )
    assert lost["arguments"]["ledger_path"] == "${ledger}"
    [objective] = experiment["nfr"]
    assert objective["metric"] == "probe.orders-lost.lost_s"
    assert objective["threshold"] == experiment["rpo_target_s"]
    regulatory = experiment["regulatory"]
    assert [item["id"] for item in regulatory["requirements"]] == [
        "dora.art11.6.sub2",
        "dora.art12.6",
    ]
    assert regulatory["scenarios"] == ["switchover"]


@pytest.mark.parametrize("lesson_id", SWITCH_IDS)
def test_a_switch_lesson_names_only_values_the_lab_fills_in(manifest, lesson_id):
    text = manifest.lesson(lesson_id).experiment_file.read_text()
    assert set(re.findall(r"\$\{(\w+)\}", text)) == {
        "orders",
        "pg_primary",
        "ledger",
    } | ({"pg_standby"} if lesson_id == "failover" else set())
    assert set(re.findall(r"\$\{(\w+)\}", text)) <= set(PLACEHOLDERS)


@pytest.mark.parametrize("lesson_id", SWITCH_IDS)
def test_a_switch_lesson_resets_the_pair_before_and_after_as_reset_does(
    manifest, lesson_id
):
    # The calls that reset the pair; the check of the orders app is no hook.
    reset = [
        (call.service, call.path, call.body, call.timeout_s)
        for call in load_table(TABLE).lab("dr").reset
        if call.method == "POST"
    ]
    lesson = manifest.lesson(lesson_id)
    for hooks in (lesson.before, lesson.after):
        assert [
            (hook.target, hook.call, hook.body, hook.timeout_s) for hook in hooks
        ] == reset
    # The standby stops first, so two servers never take writes.
    assert reset[0][:3] == ("lab-pg-standby", "/stop", {"mode": "fast"})


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_the_restore_lessons_leave_the_pair_alone(manifest, lesson_id):
    lesson = manifest.lesson(lesson_id)
    assert (lesson.before, lesson.after) == ([], [])


def test_the_switchover_is_done_when_nothing_is_lost_and_the_standby_takes_the_orders(
    manifest, tmp_path
):
    lesson = manifest.lesson("switchover")
    assert [(check.fact, check.op, check.value) for check in lesson.checks] == [
        ("status", "equals", "completed"),
        ("hypothesis_after", "equals", True),
        ("objectives.rto", "equals", "met"),
        ("rto_measured_s", "at_least", 1),
        ("objectives.rpo", "equals", "met"),
        ("rpo_measured_s", "equals", 0),
        ("step.orders-app-writes-to-the-standby.body.server", "equals", NEW_PRIMARY),
    ]
    results = check_results(lesson, facts_of(tmp_path, lesson_journal("switchover")))
    seen = {item["fact"]: item["seen"] for item in results}
    assert seen["step.orders-app-writes-to-the-standby.body.server"] == NEW_PRIMARY
    assert seen["rpo_measured_s"] == 0


def test_the_failover_is_done_when_the_crash_loses_the_orders_of_the_pause(
    manifest, tmp_path
):
    lesson = manifest.lesson("failover")
    assert [(check.fact, check.op, check.value) for check in lesson.checks] == [
        ("status", "equals", "completed"),
        ("hypothesis_after", "equals", True),
        ("objectives.rto", "equals", "met"),
        ("rto_measured_s", "at_least", 1),
        ("objectives.rpo", "equals", "met"),
        ("rpo_measured_s", "at_least", 3),
        ("step.orders-app-writes-to-the-standby.body.server", "equals", NEW_PRIMARY),
    ]
    results = check_results(lesson, facts_of(tmp_path, lesson_journal("failover")))
    seen = {item["fact"]: item["seen"] for item in results}
    assert seen["rpo_measured_s"] == 4.401603


def writes_to_the_standby_ran_out_of_time() -> tuple[str, str]:
    """The row of the step orders-app-writes-to-the-standby in the journal
    of the failover, and the row of a wait that ran out of time: the step
    failed and has no body."""
    [row] = [
        line
        for line in lesson_journal("failover").splitlines()
        if line.lstrip().startswith('"orders-app-writes-to-the-standby",')
    ]
    failed = re.sub(
        r',succeeded,(\d+),(\d+),".*",(\w*),(\w*)$',
        r',failed,\1,\2,"wait_until did not pass within 30 s",\3,\4',
        row,
    )
    assert failed != row
    return row, failed


@pytest.mark.parametrize(
    "lesson_id,swaps,failed",
    [
        # The orders app went back to the old primary: the role did not move.
        (
            "switchover",
            [("lab-pg-standby:5432", "lab-pg-primary:5432")],
            ["step.orders-app-writes-to-the-standby.body.server"],
        ),
        # A switchover that lost data was no planned stop.
        (
            "switchover",
            [("  rpo_measured_s: 0\n", "  rpo_measured_s: 0.4\n")],
            ["rpo_measured_s"],
        ),
        # A crash that lost nothing is not what the failover teaches.
        (
            "failover",
            [("  rpo_measured_s: 4.401603\n", "  rpo_measured_s: 0\n")],
            ["rpo_measured_s"],
        ),
        # The app did not take orders again in time.
        (
            "failover",
            [writes_to_the_standby_ran_out_of_time()],
            ["step.orders-app-writes-to-the-standby.body.server"],
        ),
    ],
)
def test_a_switch_journal_that_misses_the_point_of_its_lesson_fails_a_check(
    manifest, tmp_path, lesson_id, swaps, failed
):
    lesson = manifest.lesson(lesson_id)
    text = changed(lesson_journal(lesson_id), *swaps)
    results = check_results(lesson, facts_of(tmp_path, text))
    assert [item["fact"] for item in results if not item["passed"]] == failed


@pytest.mark.parametrize("lesson_id", SWITCH_IDS)
def test_the_journal_of_a_switch_lesson_runs_the_steps_of_its_experiment(
    experiments, lesson_id
):
    # The journals of lessons 4 and 5 are made by hand (conftest): they must
    # keep the title, the target and the steps of the experiment.
    journal = journal_reader.read_toon(lesson_journal(lesson_id))
    experiment = experiments[lesson_id]
    assert journal["experiment_title"] == experiment["title"]
    assert journal["target"] == experiment["target"]
    assert [step["name"] for step in journal["method_results"]] == [
        step["name"] for step in experiment["method"]
    ]
    assert journal["regulatory"]["scenarios"] == ["switchover"]


@pytest.mark.parametrize(
    "lesson_id,answer,place",
    [
        ("switchover", "None of them", 0),
        ("failover", "The orders written while the copy was paused", 2),
    ],
)
def test_the_answer_of_a_switch_lesson_is_the_data_it_loses(
    manifest, lesson_id, answer, place
):
    question = manifest.lesson(lesson_id).predict
    assert question.answer == answer
    assert question.choices.index(answer) == place


@pytest.mark.parametrize("lesson_id", SWITCH_IDS)
def test_a_switch_lesson_says_what_an_auditor_reads(manifest, lesson_id):
    lesson = manifest.lesson(lesson_id)
    assert lesson.auditor and lesson.auditor.startswith("An auditor reads")
    assert "Art. 11(6), second subparagraph" in lesson.auditor
    assert "Art. 12(6)" in lesson.auditor
    # The hooks and the run of the lesson fit in the time it allows.
    assert lesson.timeout_s >= 180


@pytest.mark.parametrize("lesson_id", SWITCH_IDS)
def test_the_standby_check_takes_only_the_standby_as_the_server(experiments, lesson_id):
    """The tolerance reads the server of the body that tumult-http prints,
    as a whole value: a longer or a prefixed name is not the standby."""
    follows = step_named(experiments[lesson_id], "orders-app-writes-to-the-standby")
    pattern = follows["tolerance"]["pattern"]

    def printed(server):
        body = json.dumps({"ok": True, "server": server})
        return json.dumps({"host": "dr-orders", "status": 200, "body": body})

    assert re.search(pattern, printed(NEW_PRIMARY))
    for other in [
        "lab-pg-standby:54321",
        "old-lab-pg-standby:5432",
        "lab-pg-primary:5432",
    ]:
        assert not re.search(pattern, printed(other)), other


@pytest.mark.parametrize("lesson_id", LESSON_IDS)
def test_a_lesson_file_says_it_restores_nothing_when_it_runs_alone(
    experiments, lesson_id
):
    """The lab restores a lost database after the run; the file has no
    rollback, so its description says what to do when it runs alone."""
    experiment = experiments[lesson_id]
    assert experiment["rollbacks"] == []
    description = experiment["description"]
    assert "rollback restores" not in description
    assert "Run alone, outside the lab, the file restores nothing" in description
    assert "restore of tumult-db-postgres" in description
