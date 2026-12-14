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
}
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
}
SLOW_LEDGER = "payments-slow-ledger.journal.toon"
RESTORE = "postgres-restore-rpo.journal.toon"
MALFORMED_INPUT = "api-malformed-input.journal.toon"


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
