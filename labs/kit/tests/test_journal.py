"""A lesson's checks are judged on the facts of the run's real Tumult journal."""

import ast
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

from labkit import journal_reader
from labkit.journal import JournalError, check_results, journal_facts
from labkit.manifest import Lesson, load_manifest

KIT = Path(__file__).resolve().parents[1] / "labkit"
JOURNALS = Path(__file__).with_name("journals")
# Run in a copy of the kit, as a lab image holds it in /app/labkit: import
# every module, then read a journal there.
IN_A_COPY = """
import importlib, json, pkgutil, sys
from pathlib import Path
import labkit
names = sorted(module.name for module in pkgutil.iter_modules(labkit.__path__))
files = [importlib.import_module("labkit." + name).__file__ for name in names]
from labkit.journal import journal_facts
facts = journal_facts(Path("journal.toon"))
print(json.dumps({"names": names, "files": files, "facts": facts}))
"""
# Real journals the repository keeps, copied here as they are. Each names the
# file it is a copy of, relative to the root of the repository.
SOURCES = {
    "payments-slow-ledger.journal.toon": (
        "tumult-test-utils/recorded/journals/02-payments-slow-ledger.journal.toon"
    ),
    "postgres-restore-rpo.journal.toon": (
        "scripts/testdata/dr-check/postgres-restore-rpo.journal.toon"
    ),
    "api-malformed-input.journal.toon": (
        "examples/recorded/api-malformed-input.journal.toon"
    ),
    "q2-postgres-resilience.gameday.journal.toon": (
        "gamedays/q2-postgres-resilience.gameday.journal.toon"
    ),
}


def quiet_run(number: int, **printed: str) -> dict[str, object]:
    """The facts of run `number` of the GameDay journal here: it completed
    with both hypotheses met, no rollback, no load of its own and no RTO or
    RPO, and its steps printed `printed`."""
    facts = {
        "status": "completed",
        "hypothesis_before": True,
        "hypothesis_after": True,
        "rollbacks": 0,
        "rollback_failures": 0,
        "load_result": False,
        **{f"load.{name}": None for name in journal_reader.LOAD_FACTS},
        "rto_measured_s": None,
        "rpo_measured_s": None,
        **{f"step.{name}": text for name, text in printed.items()},
    }
    return {f"run.{number}.{name}": value for name, value in facts.items()}


FACTS = {
    "payments-slow-ledger.journal.toon": {
        "status": "deviated",
        "hypothesis_before": True,
        "hypothesis_after": False,
        "rollbacks": 1,
        "rollback_failures": 0,
        "load_result": False,
        "load.throughput_rps": None,
        "load.latency_p50_ms": None,
        "load.latency_p95_ms": None,
        "load.latency_p99_ms": None,
        "load.error_rate": None,
        "load.total_requests": None,
        "rto_measured_s": None,
        "rpo_measured_s": None,
        "objectives.rto": "inconclusive",
        # The step slow-ledger printed nothing, so it has no fact.
        "step.payments-during-fault": "down",
    },
    "postgres-restore-rpo.journal.toon": {
        "status": "completed",
        "hypothesis_before": True,
        "hypothesis_after": True,
        "rollbacks": 0,
        "rollback_failures": 0,
        "load_result": False,
        "load.throughput_rps": None,
        "load.latency_p50_ms": None,
        "load.latency_p95_ms": None,
        "load.latency_p99_ms": None,
        "load.error_rate": None,
        "load.total_requests": None,
        "rto_measured_s": 3.758477512,
        "rpo_measured_s": 6.427896,
        "objectives.rpo": "met",
        "objectives.rto": "met",
        "step.write-before-the-backup": (
            '{"database":"orders","markers":3,"first_at":1795557011.100267,'
            '"last_at":1795557011.574879}'
        ),
        "step.back-up-the-database": (
            '{"database":"orders","path":"/tmp/postgres-restore-rpo.dump",'
            '"size_bytes":21220317,"finished_at":1795557013.635}'
        ),
        "step.write-after-the-backup": (
            '{"database":"orders","markers":9,"first_at":1795557013.706565,'
            '"last_at":1795557018.002775}'
        ),
        "step.lose-the-database": "DROP DATABASE",
        "step.clients-lost-the-database": "lost",
        "step.restore-the-backup": (
            '{"database":"orders","path":"/tmp/postgres-restore-rpo.dump",'
            '"finished_at":1795557022.321}'
        ),
    },
    "api-malformed-input.journal.toon": {
        "status": "completed",
        "hypothesis_before": True,
        "hypothesis_after": True,
        "rollbacks": 0,
        "rollback_failures": 0,
        "load_result": True,
        "load.throughput_rps": 53.15675245015714,
        "load.latency_p50_ms": 93.88239499999999,
        "load.latency_p95_ms": 130.19423799999998,
        "load.latency_p99_ms": 139.909403,
        "load.error_rate": 0,
        "load.total_requests": 3194,
        "rto_measured_s": 0,
        "rpo_measured_s": None,
        "objectives.survives-garbage": "met",
        "step.not-a-number": "400",
        "step.number-too-large": "400",
        "step.badly-encoded": "400",
        "step.far-too-long": "414",
    },
    # A GameDay journal: the score of the day and its shared load, then
    # the facts of each run under run.<n>.
    "q2-postgres-resilience.gameday.journal.toon": {
        "gameday.score": 1,
        "gameday.pass_rate": 1,
        "gameday.recovery": 1,
        "gameday.load_impact": 1,
        "gameday.compliance": 1,
        "gameday.runs": 4,
        "gameday.stopped": False,
        "gameday.passed": True,
        "load_result": True,
        "load.throughput_rps": 77.93507906072635,
        "load.latency_p50_ms": 57.573637000000005,
        "load.latency_p95_ms": 64.0185539,
        "load.latency_p99_ms": 71.7736435299999,
        "load.error_rate": 0,
        "load.total_requests": 4682,
        **quiet_run(
            1,
            **{
                "kill-connections": "pg_terminate_backend \n"
                "----------------------\n(0 rows)",
                "verify-connections-restored": "1",
            },
        ),
        **quiet_run(2),
        **quiet_run(3),
        **quiet_run(4),
    },
}
SLOW_LEDGER = "payments-slow-ledger.journal.toon"
RESTORE = "postgres-restore-rpo.journal.toon"
MALFORMED_INPUT = "api-malformed-input.journal.toon"
GAMEDAY = "q2-postgres-resilience.gameday.journal.toon"


def lesson_with(folder: Path, checks: list[dict]) -> Lesson:
    """A lesson with these checks, read through the loader as a lab reads it."""
    (folder / "run.toon").write_text(
        "title: lab lesson\ntarget:\n  system: shop\n  environment: lab\n"
    )
    manifest = {
        "format": "tumult-lab-lessons/v2",
        "lab": "dr",
        "lessons": [
            {
                "id": "journal",
                "order": 1,
                "title": "Read the journal",
                "description": "Run once and read the journal.",
                "teaches": "The journal holds the facts of a run.",
                "experiment": "run.toon",
                "phases": [{"id": "run", "title": "Run"}],
                "checks": checks,
            }
        ],
    }
    path = folder / "lessons.json"
    path.write_text(json.dumps(manifest))
    return load_manifest(path).lesson("journal")


def test_every_journal_here_names_the_file_it_is_a_copy_of():
    assert sorted(path.name for path in JOURNALS.iterdir()) == sorted(SOURCES)
    assert sorted(FACTS) == sorted(SOURCES)


@pytest.mark.parametrize("name", sorted(FACTS))
def test_a_journal_gives_the_facts_the_proof_check_reads(name):
    assert journal_facts(JOURNALS / name) == FACTS[name]


@pytest.mark.parametrize(
    "name,check,passed",
    [
        (SLOW_LEDGER, {"fact": "status", "op": "equals", "value": "deviated"}, True),
        (SLOW_LEDGER, {"fact": "status", "op": "in", "value": ["completed"]}, False),
        (
            SLOW_LEDGER,
            {"fact": "hypothesis_before", "op": "equals", "value": True},
            True,
        ),
        (
            SLOW_LEDGER,
            {"fact": "hypothesis_before", "op": "equals", "value": False},
            False,
        ),
        (
            SLOW_LEDGER,
            {"fact": "hypothesis_after", "op": "equals", "value": False},
            True,
        ),
        (
            SLOW_LEDGER,
            {"fact": "hypothesis_after", "op": "equals", "value": True},
            False,
        ),
        (SLOW_LEDGER, {"fact": "rollbacks", "op": "equals", "value": 1}, True),
        (SLOW_LEDGER, {"fact": "rollbacks", "op": "at_least", "value": 2}, False),
        (SLOW_LEDGER, {"fact": "rollback_failures", "op": "at_most", "value": 0}, True),
        (
            SLOW_LEDGER,
            {"fact": "rollback_failures", "op": "at_least", "value": 1},
            False,
        ),
        (MALFORMED_INPUT, {"fact": "load_result", "op": "equals", "value": True}, True),
        (SLOW_LEDGER, {"fact": "load_result", "op": "equals", "value": True}, False),
        (
            MALFORMED_INPUT,
            {"fact": "load.latency_p95_ms", "op": "at_most", "value": 150},
            True,
        ),
        (
            MALFORMED_INPUT,
            {"fact": "load.latency_p99_ms", "op": "at_least", "value": 200},
            False,
        ),
        (
            MALFORMED_INPUT,
            {"fact": "load.throughput_rps", "op": "at_least", "value": 50},
            True,
        ),
        (
            MALFORMED_INPUT,
            {"fact": "load.error_rate", "op": "at_most", "value": 0},
            True,
        ),
        (
            MALFORMED_INPUT,
            {"fact": "load.total_requests", "op": "at_least", "value": 5000},
            False,
        ),
        (
            SLOW_LEDGER,
            {"fact": "load.latency_p50_ms", "op": "at_least", "value": 0},
            False,
        ),
        (RESTORE, {"fact": "rto_measured_s", "op": "at_most", "value": 30}, True),
        (RESTORE, {"fact": "rto_measured_s", "op": "at_most", "value": 2}, False),
        (SLOW_LEDGER, {"fact": "rto_measured_s", "op": "at_least", "value": 0}, False),
        (RESTORE, {"fact": "rpo_measured_s", "op": "at_most", "value": 30}, True),
        (RESTORE, {"fact": "rpo_measured_s", "op": "at_most", "value": 5}, False),
        (SLOW_LEDGER, {"fact": "rpo_measured_s", "op": "at_least", "value": 0}, False),
        (RESTORE, {"fact": "objectives.rpo", "op": "equals", "value": "met"}, True),
        (SLOW_LEDGER, {"fact": "objectives.rto", "op": "in", "value": ["met"]}, False),
        (
            SLOW_LEDGER,
            {"fact": "objectives.rpo", "op": "equals", "value": "met"},
            False,
        ),
        (
            RESTORE,
            {"fact": "step.clients-lost-the-database", "op": "equals", "value": "lost"},
            True,
        ),
        (
            RESTORE,
            {"fact": "step.lose-the-database", "op": "equals", "value": "lost"},
            False,
        ),
        # A step that printed nothing fails a check of what it printed.
        (
            SLOW_LEDGER,
            {"fact": "step.slow-ledger", "op": "in", "value": ["", "down"]},
            False,
        ),
    ],
)
def test_each_kind_of_fact_passes_and_fails_on_a_real_journal(
    tmp_path, name, check, passed
):
    lesson = lesson_with(tmp_path, [check])
    [result] = check_results(lesson, journal_facts(JOURNALS / name))
    assert result["passed"] is passed
    assert lesson.failed_checks(journal_facts(JOURNALS / name)) == (
        () if passed else tuple(lesson.checks)
    )


def test_each_check_shows_the_journal_value_and_whether_it_passed(tmp_path):
    lesson = lesson_with(
        tmp_path,
        [
            {"fact": "status", "op": "in", "value": ["completed", "deviated"]},
            {"fact": "hypothesis_after", "op": "equals", "value": True},
            {"fact": "objectives.rpo", "op": "equals", "value": "met"},
        ],
    )
    results = check_results(lesson, journal_facts(JOURNALS / SLOW_LEDGER))
    assert results == [
        {
            "fact": "status",
            "op": "in",
            "value": ["completed", "deviated"],
            "seen": "deviated",
            "passed": True,
        },
        {
            "fact": "hypothesis_after",
            "op": "equals",
            "value": True,
            "seen": False,
            "passed": False,
        },
        {
            "fact": "objectives.rpo",
            "op": "equals",
            "value": "met",
            "seen": None,
            "passed": False,
        },
    ]
    assert json.loads(json.dumps(results, allow_nan=False)) == results


START_NS = 1_797_000_000_000_000_000


def at_ns(seconds: float) -> int:
    """A time of the run: `seconds` after its start, in nanoseconds."""
    return START_NS + round(seconds * 1e9)


def loaded_run(
    errors: list[float],
    outage: tuple[float, float | None] | None,
    slo: str = "",
) -> str:
    """A journal of a run under load, in the layout Tumult writes: windows of
    2 s from the start with these error rates, the outage the probes saw
    (from, to; to is None when the run did not recover), and `slo`, the
    block slo_impacts as it is."""
    windows = "".join(
        f"    - ts_ns: {at_ns(2 * place)}\n"
        "      duration_s: 2.004\n"
        "      vus: 4\n"
        f"      error_rate: {rate}\n"
        for place, rate in enumerate(errors)
    )
    post = "post_result: null\n"
    if outage is not None:
        start, end = outage
        recovered = "null" if end is None else at_ns(end)
        post = (
            "post_result:\n"
            f"  outage_started_at_ns: {at_ns(start)}\n"
            f"  recovered_at_ns: {recovered}\n"
        )
    return (
        "experiment_title: lab under load\n"
        "status: completed\n"
        f"{post}"
        "load_result:\n"
        "  tool: oha\n"
        f"  samples[{len(errors)}]:\n"
        f"{windows}"
        f"{slo}"
    )


def facts_of(tmp_path: Path, text: str) -> dict:
    path = tmp_path / "journal.toon"
    path.write_text(text)
    return journal_facts(path)


def test_the_windows_of_a_load_say_what_they_saw_of_the_outage(tmp_path):
    # The outage runs from 3 s to 7.5 s: the windows from 2, 4 and 6 s
    # saw it, and the first two of them had errors.
    facts = facts_of(tmp_path, loaded_run([0, 0.5, 1.0, 0, 0, 0], (3, 7.5)))
    assert facts["windows.during_outage"] == 3
    assert facts["windows.with_errors_during_outage"] == 2
    assert facts["windows.cover_outage"] is True


def test_windows_that_end_before_the_recovery_do_not_cover_the_outage(tmp_path):
    facts = facts_of(tmp_path, loaded_run([0, 0.5, 1.0], (3, 7.5)))
    assert facts["windows.cover_outage"] is False
    # Windows that start after the outage began do not cover it either.
    facts = facts_of(tmp_path, loaded_run([0.2, 0, 0, 0, 0], (-1, 3)))
    assert facts["windows.cover_outage"] is False
    assert facts["windows.during_outage"] == 2


@pytest.mark.parametrize(
    "errors,outage",
    [([0, 0.5, 0], (1, None)), ([0, 0, 0], None), ([], (1, 3))],
    ids=["did-not-recover", "no-outage", "no-windows"],
)
def test_a_run_with_no_outage_seen_end_to_end_has_no_window_facts(
    tmp_path, errors, outage
):
    facts = facts_of(tmp_path, loaded_run(errors, outage))
    assert not [name for name in facts if name.startswith("windows.")]


SLO_IMPACT = """\
slo_impacts[1]:
  - slo_id: lab-checkout-availability
    objectives[1]: back-to-normal
    target: 0.995
    window_days: 30
    probes[1]: checkout
    valid_events: 64
    bad_events: 13
    burn_rate: 40.625
    budget_burned: 0.001003
    downtime_seen_s: 13.04
    recovered: true
    rts:
      critical_service: true
      time_to_detect_s: 259.2
      detected_by: page
      time_to_act_s: 900
      time_to_recover_s: 13.04
      projected_downtime_s: 1172.24
      limbs[2]{limb,over_s,applies,time_left_to_act_s,met}:
        rts1772.art9.3.a,86400,true,86127.76,false
        rts1772.art9.3.b,7200,true,6927.76,false
      criterion_met: false
"""


def test_each_slo_a_run_names_gives_what_the_run_cost_it(tmp_path):
    facts = facts_of(tmp_path, loaded_run([0, 1.0, 0], (2, 4), SLO_IMPACT))
    slo = "slo.lab-checkout-availability"
    assert {name: value for name, value in facts.items() if name.startswith(slo)} == {
        f"{slo}.budget_burned": 0.001003,
        f"{slo}.downtime_seen_s": 13.04,
        f"{slo}.bad_events": 13,
        f"{slo}.valid_events": 64,
        f"{slo}.rts_met": False,
        # A journal written before the band at start, or by a run that could
        # not read the budget, keeps no band.
        f"{slo}.band_at_start": None,
    }


def test_the_band_an_slo_had_when_the_run_started_is_a_fact(tmp_path):
    advice = (
        "    advice_at_start:\n"
        "      band: care\n"
        '      reason: "40 % of the error budget is left, under 50 %: test with '
        'care, with a small blast radius and off peak."\n'
        "      budget_left: 0.4\n"
        "      burn_rate: 0.8\n"
    )
    facts = facts_of(tmp_path, loaded_run([0, 1.0, 0], (2, 4), SLO_IMPACT + advice))
    assert facts["slo.lab-checkout-availability.band_at_start"] == "care"


def test_an_slo_whose_events_saw_no_outage_has_no_rts_reading(tmp_path):
    quiet = (
        "slo_impacts[1]:\n"
        "  - slo_id: lab-checkout-availability\n"
        "    valid_events: 40\n"
        "    bad_events: 0\n"
        "    budget_burned: 0\n"
        "    downtime_seen_s: 0\n"
    )
    facts = facts_of(tmp_path, loaded_run([0, 0], None, quiet))
    assert facts["slo.lab-checkout-availability.downtime_seen_s"] == 0
    assert facts["slo.lab-checkout-availability.rts_met"] is None


def gameday_text() -> str:
    return (JOURNALS / GAMEDAY).read_text()


def test_a_gameday_below_the_bar_of_0_90_did_not_pass(tmp_path):
    below = gameday_text().replace("  overall: 1\n", "  overall: 0.89\n")
    facts = facts_of(tmp_path, below)
    assert facts["gameday.score"] == 0.89
    assert facts["gameday.stopped"] is False
    assert facts["gameday.passed"] is False
    at_bar = gameday_text().replace("  overall: 1\n", "  overall: 0.9\n")
    assert facts_of(tmp_path, at_bar)["gameday.passed"] is True


def test_a_gameday_that_stopped_did_not_pass_whatever_its_score(tmp_path):
    stopped = gameday_text().rstrip("\n") + (
        "\nstopped:\n  experiment: pg-mem-stress.toon\n  position: 4\n"
        "  reason: the game day was cancelled\n"
    )
    facts = facts_of(tmp_path, stopped)
    assert facts["gameday.score"] == 1
    assert facts["gameday.stopped"] is True
    assert facts["gameday.passed"] is False


def test_a_part_of_the_score_that_was_not_measured_is_no_fact(tmp_path):
    unmeasured = gameday_text().replace("  load_impact_tolerance: 1\n", "")
    facts = facts_of(tmp_path, unmeasured)
    assert facts["gameday.load_impact"] is None
    assert facts["gameday.recovery"] == 1


def test_a_check_reads_one_run_of_a_gameday(tmp_path):
    facts = journal_facts(JOURNALS / GAMEDAY)
    lesson = lesson_with(
        tmp_path,
        [
            {"fact": "gameday.passed", "op": "equals", "value": True},
            {
                "fact": "run.1.step.verify-connections-restored",
                "op": "equals",
                "value": "1",
            },
            {"fact": "run.5.status", "op": "equals", "value": "completed"},
        ],
    )
    assert [check["passed"] for check in check_results(lesson, facts)] == [
        True,
        True,
        False,
    ]


def test_a_missing_journal_is_a_lesson_error_never_a_pass(tmp_path):
    for path in (None, tmp_path / "journal.toon", tmp_path):
        with pytest.raises(JournalError) as error:
            journal_facts(path)
        assert "left no Tumult journal" in str(error.value)


@pytest.mark.parametrize(
    "content,reason",
    [
        (b"status: completed\n    deeper: 1\n", "line 2: unexpected indent"),
        (b"status: completed\n- stray\n", "line 2: not a key line"),
        (
            b"status: completed\nrollback_results[2]:\n  - name: reset\n",
            "line 2: rollback_results names 2 values and has 1",
        ),
        (b"status: completed\n\xff\xfe\n", "cannot be read"),
        (b"experiment_title: lesson\n", "it has no status"),
        (b"", "it has no status"),
        (
            b"status: completed\nobjectives:\n  verdicts[1]{state}:\n    met\n",
            "cannot be read",
        ),
        (b"status: completed\nobjectives: none\n", "cannot be read"),
        (b"status: completed\nrollback_results: 3\n", "cannot be read"),
        (b"gameday_id: d1\nexperiment_journals: 3\n", "cannot be read"),
        (
            b"gameday_id: d1\nexperiment_journals[1]:\n  - experiment_title: x\n",
            "run 1 of the GameDay has no status",
        ),
    ],
)
def test_an_unreadable_journal_is_a_lesson_error_never_a_pass(
    tmp_path, content, reason
):
    path = tmp_path / "journal.toon"
    path.write_bytes(content)
    with pytest.raises(JournalError) as error:
        journal_facts(path)
    assert reason in str(error.value)
    assert str(error.value).startswith("The Tumult journal of the run ")


def test_a_journal_the_lab_may_not_read_is_a_lesson_error(tmp_path):
    path = tmp_path / "journal.toon"
    path.write_bytes((JOURNALS / SLOW_LEDGER).read_bytes())
    path.chmod(0)
    try:
        with pytest.raises(JournalError) as error:
            journal_facts(path)
    finally:
        path.chmod(0o600)
    assert "cannot be read" in str(error.value)


def test_the_reader_needs_only_the_standard_library():
    """scripts/check-proof-journals.py loads the reader without the kit's packages."""
    tree = ast.parse(Path(journal_reader.__file__).read_text())
    imported = {
        alias.name.split(".")[0]
        for node in ast.walk(tree)
        if isinstance(node, ast.Import)
        for alias in node.names
    } | {
        (node.module or "").split(".")[0]
        for node in ast.walk(tree)
        if isinstance(node, ast.ImportFrom)
    }
    assert imported
    assert imported <= sys.stdlib_module_names


def test_the_kit_reads_journals_from_a_copy_outside_the_repository(tmp_path):
    """A lab image has no scripts folder: the kit finds no file through the repo."""
    app = tmp_path / "app"
    shutil.copytree(KIT, app / "labkit", ignore=shutil.ignore_patterns("__pycache__"))
    shutil.copy(JOURNALS / SLOW_LEDGER, app / "journal.toon")
    done = subprocess.run(
        [sys.executable, "-c", IN_A_COPY],
        cwd=app,
        env={"PATH": os.defpath, "HOME": str(tmp_path)},
        capture_output=True,
        text=True,
        check=False,
    )
    assert done.returncode == 0, done.stderr
    result = json.loads(done.stdout)
    assert {"journal", "journal_reader", "manifest", "runs"} <= set(result["names"])
    assert all(Path(file).parent == app / "labkit" for file in result["files"])
    assert result["facts"] == FACTS[SLOW_LEDGER]


def http_journal(folder: Path, name: str, body: object) -> Path:
    """A journal whose step `name` printed the line of a tumult-http step
    that got `body` as the answer of its target."""
    line = json.dumps(
        {
            "host": "shop",
            "port": 5000,
            "status": 200,
            "time_ms": 4,
            "body": body if isinstance(body, str) else json.dumps(body),
            "body_truncated": False,
        }
    )
    path = folder / "journal.toon"
    path.write_text(
        "status: completed\nmethod_results[1]:\n"
        f"  - name: {name}\n    output: {json.dumps(line)}\n"
    )
    return path


def test_an_http_step_gives_each_value_of_the_body_it_got_as_a_fact(tmp_path):
    body = {
        "server": "lab-pg-standby:5432",
        "payment": {"fallbacks": 2, "breaker": None},
        "simulation": True,
        "faults": [],
    }
    facts = journal_facts(http_journal(tmp_path, "writes", body))
    assert facts["step.writes.body.server"] == "lab-pg-standby:5432"
    assert facts["step.writes.body.payment.fallbacks"] == 2
    assert facts["step.writes.body.payment.breaker"] is None
    assert facts["step.writes.body.simulation"] is True
    # A list is no value a check can name.
    assert "step.writes.body.faults" not in facts
    # The line itself is still the text the step printed.
    assert json.loads(facts["step.writes"])["status"] == 200


@pytest.mark.parametrize("body", ["ready", "[1, 2]", "{not json"])
def test_a_body_that_is_no_json_object_gives_no_value_fact(tmp_path, body):
    facts = journal_facts(http_journal(tmp_path, "ready", body))
    assert not [name for name in facts if name.startswith("step.ready.body.")]
    assert "step.ready" in facts


@pytest.mark.parametrize(
    ("check", "passed"),
    [
        (
            {"fact": "step.paid.body.payment.fallbacks", "op": "at_least", "value": 1},
            True,
        ),
        (
            {"fact": "step.paid.body.payment.fallbacks", "op": "equals", "value": 0},
            False,
        ),
        (
            {
                "fact": "step.paid.body.server",
                "op": "equals",
                "value": "lab-pg-standby:5432",
            },
            True,
        ),
        ({"fact": "step.paid.body.server", "op": "in", "value": ["none"]}, False),
        ({"fact": "step.paid.body.missing", "op": "equals", "value": "x"}, False),
    ],
)
def test_a_lesson_checks_a_value_of_the_body_an_http_step_got(tmp_path, check, passed):
    body = {"server": "lab-pg-standby:5432", "payment": {"fallbacks": 3}}
    lesson = lesson_with(tmp_path, [check])
    [result] = check_results(
        lesson, journal_facts(http_journal(tmp_path, "paid", body))
    )
    assert result["passed"] is passed
