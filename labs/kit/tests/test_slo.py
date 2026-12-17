"""Each run of a lab is checked against the SLO of its target with the real
`tumult slo check`, and the lesson checks read the result as facts.

The outputs in tests/slo-check are what the real `tumult slo check` printed
on recorded lab journals (scripts/proof/slo-check/check.py checks them
against a Tumult binary, and records them again with --bless). The fake Tumult of these tests prints them back, so the kit reads
what the real command prints.
"""

import asyncio
import json
import os
import sys
from pathlib import Path

import pytest
from conftest import DemoLab

from labkit.manifest import Check
from labkit.slo import (
    RESULTS,
    check_arguments,
    check_facts,
    read_check,
    run_check,
    slo_id,
)

OUTPUTS = Path(__file__).with_name("slo-check")
SHOP_SLO = (
    Path(__file__).resolve().parents[3] / "perf-lab/perflab/slos/checkout.slo.yaml"
)
# The id of a run, the name of its folder.
RUN_ID = "c" * 32
# A fake `tumult slo check`: it keeps its arguments, prints the output the
# file `answer` next to it names, and exits with the code in that file.
FAKE_CHECK = """#!{python}
import json, os, pathlib, sys, time
here = pathlib.Path(sys.argv[0]).resolve().parent
(here / "pid").write_text(str(os.getpid()))
(here / "args").write_text(json.dumps(sys.argv[1:]))
name, code = (here / "answer").read_text().split()
if name == "hang":
    time.sleep(60)
if name == "error":
    print("Error: cannot read the journal journal.toon", file=sys.stderr)
else:
    print((pathlib.Path({outputs!r}) / (name + ".txt")).read_text(), end="")
raise SystemExit(int(code))
"""


def output(name: str) -> str:
    return (OUTPUTS / f"{name}.txt").read_text()


@pytest.fixture
def fake_check(tmp_path: Path) -> Path:
    binary = tmp_path / "bin" / "tumult"
    binary.parent.mkdir()
    binary.write_text(FAKE_CHECK.format(python=sys.executable, outputs=str(OUTPUTS)))
    binary.chmod(0o700)
    return binary


def answer(fake: Path, name: str, code: int) -> None:
    (fake.parent / "answer").write_text(f"{name} {code}")


def test_the_check_runs_slo_check_on_the_slo_file_and_the_journal():
    assert check_arguments(Path("/lab/checkout.slo.yaml"), Path("/run/j.toon")) == [
        "slo",
        "check",
        "/lab/checkout.slo.yaml",
        "--journal",
        "/run/j.toon",
    ]


def test_the_id_of_an_slo_file_is_read_from_its_id_line():
    assert slo_id(SHOP_SLO) == "lab-checkout-availability"


def test_a_file_with_no_id_line_has_no_id(tmp_path):
    path = tmp_path / "none.slo.yaml"
    path.write_text("name: no id here\n")
    assert slo_id(path) is None


def test_a_run_that_met_the_target_says_so_with_its_events():
    check = read_check(SHOP_SLO, 0, output("met"), "")
    assert check["result"] == "met"
    assert check["slo"] == "lab-checkout-availability"
    assert (check["good"], check["valid"]) == (24, 24)
    assert check["attainment"] == 1
    assert check["target"] == 0.995
    assert check["window_days"] == 30
    assert check["probes"] == ["checkout"]
    assert check["exit_code"] == 0
    assert check["command"] == (
        "tumult slo check checkout.slo.yaml --journal tumult-<run id>.toon"
    )
    assert check["output"] == output("met").splitlines()
    assert check["words"] == (
        "Met by this run: 24 of 24 samples of checkout were good (100 %), "
        "at or above the target of 99.5 %."
    )


def test_a_run_that_missed_the_target_says_the_lesson_checks_decide():
    check = read_check(SHOP_SLO, 1, output("missed"), "")
    assert check["result"] == "missed"
    assert (check["good"], check["valid"]) == (52, 62)
    assert check["attainment"] == pytest.approx(52 / 62)
    assert check["words"] == (
        "Missed by this run: 52 of 62 samples of checkout were good (83.87 %), "
        "below the target of 99.5 %. A lesson that breaks a promise on purpose "
        "misses the SLO too: the checks of the lesson decide whether it is done."
    )


def test_a_run_with_no_sample_of_the_probe_has_nothing_to_judge():
    check = read_check(SHOP_SLO, 4, output("nothing"), "")
    assert check["result"] == "nothing_to_judge"
    assert (check["good"], check["valid"]) == (0, 0)
    assert check["attainment"] is None
    assert check["words"] == (
        "Nothing to judge: the run has no sample of checkout, the probe the "
        "SLO reads. Its probes: shop-ready."
    )


def test_a_run_with_no_probe_sample_at_all_has_nothing_to_judge():
    text = (
        "SLO lab-checkout-availability: availability, target 99.5 % over 30 days\n"
        "The run has no probe sample.\n"
    )
    check = read_check(SHOP_SLO, 4, text, "")
    assert check["result"] == "nothing_to_judge"
    assert check["words"] == "Nothing to judge: the run has no probe sample."


def test_a_check_that_failed_to_run_names_the_reason_and_has_no_result():
    check = read_check(SHOP_SLO, 1, "", "Error: cannot read the journal journal.toon\n")
    assert check["result"] is None
    assert check["exit_code"] == 1
    assert check["words"] == (
        "The check did not run: Error: cannot read the journal journal.toon"
    )


def test_a_check_that_failed_says_the_error_of_the_log_line_of_tumult():
    # What the real command printed for the journal of a GameDay.
    err = (OUTPUTS / "gameday.err").read_text()
    check = read_check(SHOP_SLO, 1, "", err)
    assert check["result"] is None
    assert check["words"] == (
        "The check did not run: cannot read the journal "
        "resilience-lab/tests/journals/the-gameday.journal.toon: failed to decode "
        "journal from TOON: Deserialization error: missing field `experiment_title`"
    )


def test_an_exit_code_that_does_not_match_its_output_is_no_result():
    check = read_check(SHOP_SLO, 0, output("missed"), "")
    assert check["result"] is None
    assert check["words"].startswith("The check did not run: ")


def test_the_facts_of_a_check_are_its_result_share_events_and_advice():
    check = read_check(SHOP_SLO, 1, output("missed"), "")
    assert check_facts(check) == {
        "slo_check.result": "missed",
        "slo_check.attainment": pytest.approx(52 / 62),
        "slo_check.good_events": 52,
        "slo_check.valid_events": 62,
        "slo_check.band": "freeze",
        "slo_check.reason": (
            "The error budget is spent: inject no fault in this environment and "
            "only verify fixes."
        ),
    }


@pytest.mark.parametrize(
    "name,code,band,reason",
    [
        (
            "met",
            0,
            "room",
            "100 % of the error budget is left and the burn rate of the last day "
            "is 0: chaos and load tests on this SLI are affordable.",
        ),
        (
            "missed",
            1,
            "freeze",
            "The error budget is spent: inject no fault in this environment and "
            "only verify fixes.",
        ),
    ],
)
def test_a_check_reads_the_test_advice_of_the_events_of_the_run(
    name, code, band, reason
):
    check = read_check(SHOP_SLO, code, output(name), "")
    assert (check["band"], check["reason"]) == (band, reason)


def test_a_check_with_nothing_to_judge_gives_no_advice():
    check = read_check(SHOP_SLO, 4, output("nothing"), "")
    assert (check["band"], check["reason"]) == (None, None)


def test_a_run_with_no_check_has_none_of_its_facts():
    assert check_facts(None) == dict.fromkeys(
        [
            "slo_check.result",
            "slo_check.attainment",
            "slo_check.good_events",
            "slo_check.valid_events",
            "slo_check.band",
            "slo_check.reason",
        ]
    )


def test_a_lesson_may_check_the_result_and_numbers_of_the_slo_check():
    assert Check(fact="slo_check.result", op="equals", value="missed")
    assert Check(fact="slo_check.result", op="in", value=list(RESULTS))
    assert Check(fact="slo_check.attainment", op="at_most", value=0.5)
    assert Check(fact="slo_check.valid_events", op="at_least", value=10)
    with pytest.raises(ValueError, match="one of met, missed, nothing_to_judge"):
        Check(fact="slo_check.result", op="equals", value="breached")
    with pytest.raises(ValueError, match="slo_check.result takes equals or in"):
        Check(fact="slo_check.result", op="at_least", value=1)


def test_a_lesson_may_check_the_band_of_the_slo_check_and_the_band_at_start():
    assert Check(fact="slo_check.band", op="in", value=["room", "care"])
    assert Check(fact="slo_check.reason", op="equals", value="any words")
    assert Check(
        fact="slo.lab-checkout-availability.band_at_start", op="equals", value="room"
    )
    for fact in ("slo_check.band", "slo.lab-checkout-availability.band_at_start"):
        with pytest.raises(ValueError, match="one of room, care, protect, freeze"):
            Check(fact=fact, op="equals", value="hot")


async def test_the_real_command_runs_on_the_journal_and_its_result_is_read(
    tmp_path, fake_check
):
    answer(fake_check, "missed", 1)
    journal = tmp_path / "journal.toon"
    journal.write_text("status: completed\n")
    check = await run_check(str(fake_check), SHOP_SLO, journal, tmp_path)
    assert check["result"] == "missed"
    assert json.loads((fake_check.parent / "args").read_text()) == [
        "slo",
        "check",
        str(SHOP_SLO),
        "--journal",
        str(journal),
    ]


async def test_the_check_prints_the_command_on_the_journal_the_learner_saves(
    tmp_path, fake_check
):
    # Tumult journal on the page of a run saves it as tumult-<run id>.toon.
    answer(fake_check, "missed", 1)
    folder = tmp_path / RUN_ID
    folder.mkdir()
    journal = folder / "journal.toon"
    journal.write_text("status: completed\n")
    check = await run_check(str(fake_check), SHOP_SLO, journal, folder)
    assert check["command"] == (
        f"tumult slo check checkout.slo.yaml --journal tumult-{RUN_ID}.toon"
    )


async def test_a_check_that_did_not_run_names_the_saved_journal_too(tmp_path):
    folder = tmp_path / RUN_ID
    folder.mkdir()
    check = await run_check(
        str(tmp_path / "no-tumult"), SHOP_SLO, folder / "journal.toon", folder
    )
    assert check["result"] is None
    assert check["command"] == (
        f"tumult slo check checkout.slo.yaml --journal tumult-{RUN_ID}.toon"
    )


async def test_a_command_that_fails_gives_its_error_as_the_reason(tmp_path, fake_check):
    answer(fake_check, "error", 1)
    check = await run_check(str(fake_check), SHOP_SLO, tmp_path / "j.toon", tmp_path)
    assert check["result"] is None
    assert check["words"] == (
        "The check did not run: Error: cannot read the journal journal.toon"
    )


async def test_a_command_that_does_not_answer_in_time_is_stopped(tmp_path, fake_check):
    answer(fake_check, "hang", 0)
    check = await run_check(
        str(fake_check), SHOP_SLO, tmp_path / "j.toon", tmp_path, timeout_s=0.5
    )
    assert check["result"] is None
    assert check["words"] == (
        "The check did not run: tumult slo check did not answer within 0.5 s, "
        "so the lab stopped it."
    )


async def test_a_missing_tumult_is_a_reason_not_a_crash(tmp_path):
    check = await run_check(
        str(tmp_path / "no-tumult"), SHOP_SLO, tmp_path / "j.toon", tmp_path
    )
    assert check["result"] is None
    assert check["words"].startswith("The check did not run: ")


async def test_a_stop_during_the_check_ends_the_command(tmp_path, fake_check):
    answer(fake_check, "hang", 0)
    task = asyncio.create_task(
        run_check(str(fake_check), SHOP_SLO, tmp_path / "j.toon", tmp_path)
    )
    pid_file = fake_check.parent / "pid"
    for _ in range(250):
        if pid_file.is_file():
            break
        await asyncio.sleep(0.02)
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    with pytest.raises(ProcessLookupError):
        os.kill(int(pid_file.read_text()), 0)


def run_folder(lab: DemoLab, journal: bool = True) -> dict:
    """A finished run of `lab` with a journal on disk, or none."""
    record = {"id": "c" * 32, "events": []}
    folder = lab.data_dir / record["id"]
    folder.mkdir()
    if journal:
        (folder / "journal.toon").write_text("status: completed\n")
    return record


async def test_a_lab_keeps_the_check_of_its_slo_on_the_run(tmp_path, fake_check):
    answer(fake_check, "missed", 1)
    lab = DemoLab(tmp_path / "data", str(fake_check), slo=SHOP_SLO)
    record = run_folder(lab)
    await lab._check_slo(record)
    assert record["slo_check"]["result"] == "missed"
    assert record["events"][-1]["message"] == (
        "tumult slo check: " + record["slo_check"]["words"]
    )
    saved = json.loads((lab.data_dir / record["id"] / "run.json").read_text())
    assert saved["slo_check"]["result"] == "missed"


async def test_a_lab_with_no_slo_file_checks_nothing(tmp_path, fake_check):
    answer(fake_check, "missed", 1)
    lab = DemoLab(tmp_path / "data", str(fake_check))
    record = run_folder(lab)
    await lab._check_slo(record)
    assert "slo_check" not in record
    assert not (fake_check.parent / "args").exists()


async def test_a_run_with_no_journal_is_not_checked(tmp_path, fake_check):
    answer(fake_check, "missed", 1)
    lab = DemoLab(tmp_path / "data", str(fake_check), slo=SHOP_SLO)
    record = run_folder(lab, journal=False)
    await lab._check_slo(record)
    assert "slo_check" not in record
    assert not (fake_check.parent / "args").exists()
