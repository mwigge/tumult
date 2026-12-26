"""The run lifecycle keeps one run at a time and its evidence on disk."""

import asyncio
import json
import os
import signal
import sys

import pytest
from conftest import DemoLab

from labkit import runs
from labkit.estimate import Estimate
from labkit.hooks import Target
from labkit.runs import (
    MAX_RUNS,
    LabBusy,
    RunSlot,
    atomic_json,
    control_token,
    target_host,
)


async def test_a_stopped_run_keeps_its_prediction_unjudged(tmp_path, fake_tumult):
    lab = DemoLab(tmp_path / "data", fake_tumult)
    run = await lab.start("hang", Estimate(expected_outcome="deviated"))
    await wait_for_file(tmp_path / "data" / run["id"] / "pid")
    stopped = await lab.stop(run["id"])
    assert stopped["status"] == "stopped"
    assert stopped["estimate"] == {"expected_outcome": "deviated", "accuracy": None}


def test_a_journal_the_lab_cannot_read_leaves_the_prediction_unjudged(
    tmp_path, fake_tumult, caplog
):
    lab = DemoLab(tmp_path / "data", fake_tumult)
    run_id = "b" * 32
    folder = tmp_path / "data" / run_id
    folder.mkdir()
    (folder / "journal.toon").write_text("status: deviated\n    estimate: wrong\n")
    record = {
        "id": run_id,
        "estimate": {"expected_outcome": "deviated", "accuracy": None},
    }
    with caplog.at_level("WARNING", logger="labkit.runs"):
        lab._judge_estimate(record)
    assert record["estimate"] == {"expected_outcome": "deviated", "accuracy": None}
    assert f"The estimate of run {run_id} is not judged" in caplog.text


async def wait_for_file(path, seconds=10.0):
    for _ in range(int(seconds / 0.02)):
        if path.is_file():
            return
        await asyncio.sleep(0.02)
    pytest.fail(f"{path.name} never appeared")


def process_is_gone(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


async def test_a_finished_run_is_saved_and_reloaded_from_disk(tmp_path, fake_tumult):
    lab = DemoLab(tmp_path / "data", fake_tumult)
    run = await lab.start("steady")
    assert run["status"] == "running"
    assert run["measure"] is None
    await lab._task
    result = await lab.get(run["id"])
    assert result["status"] == "completed"
    assert result["phase"] == "complete"
    assert result["finished_at"] is not None
    assert result["journal_available"] is True
    assert lab.active_run_id is None
    saved = json.loads((tmp_path / "data" / run["id"] / "run.json").read_text())
    assert saved["status"] == "completed"
    restored = DemoLab(tmp_path / "data", fake_tumult)
    assert (await restored.get(run["id"]))["events"] == result["events"]


async def test_the_tumult_run_gets_a_private_log_and_its_own_folder(
    tmp_path, fake_tumult
):
    lab = DemoLab(tmp_path / "data", fake_tumult)
    run = await lab.start("steady")
    await lab._task
    folder = tmp_path / "data" / run["id"]
    assert (folder / "tumult.log").stat().st_mode & 0o777 == 0o600
    assert folder.stat().st_mode & 0o777 == 0o700
    assert (folder / "pid").is_file()


async def test_only_one_run_can_be_active_and_stop_frees_the_slot(
    tmp_path, fake_tumult
):
    lab = DemoLab(tmp_path, fake_tumult, name="chaos lab")
    run = await lab.start("hang")
    await wait_for_file(tmp_path / run["id"] / "pid")
    # A second run of the same lab names the lesson that runs.
    with pytest.raises(LabBusy) as busy:
        await lab.start("steady")
    assert str(busy.value) == (
        "The chaos lab is running the lesson Hanging run. "
        "Wait until it ends, or stop it there."
    )
    pid = int((tmp_path / run["id"] / "pid").read_text())
    stopped = await lab.stop(run["id"])
    assert stopped["status"] == "stopped"
    assert lab.active_run_id is None
    assert process_is_gone(pid)
    second = await lab.start("steady")
    await lab._task
    assert (await lab.get(second["id"]))["status"] == "completed"


async def test_a_process_that_ignores_the_stop_signal_is_killed(
    tmp_path, fake_tumult, monkeypatch
):
    monkeypatch.setattr(runs, "STOP_GRACE_S", 0.2)
    lab = DemoLab(tmp_path, fake_tumult)
    run = await lab.start("ignore-stop")
    await wait_for_file(tmp_path / run["id"] / "pid")
    pid = int((tmp_path / run["id"] / "pid").read_text())
    result = await asyncio.wait_for(lab.stop(run["id"]), 5)
    assert result["status"] == "stopped"
    assert process_is_gone(pid)


async def test_terminate_sends_sigint_to_the_whole_process_group_first(
    tmp_path, fake_tumult, monkeypatch
):
    sent = []
    real_killpg = os.killpg

    def record(pid, number):
        sent.append(number)
        real_killpg(pid, number)

    monkeypatch.setattr(runs.os, "killpg", record)
    lab = DemoLab(tmp_path, fake_tumult)
    run = await lab.start("hang")
    await wait_for_file(tmp_path / run["id"] / "pid")
    await lab.stop(run["id"])
    assert sent == [signal.SIGINT]


async def test_a_run_over_its_time_cap_is_stopped_and_failed(tmp_path, fake_tumult):
    lab = DemoLab(tmp_path, fake_tumult)
    lab.timeout_s = 0.5
    run = await lab.start("hang")
    await wait_for_file(tmp_path / run["id"] / "pid")
    pid = int((tmp_path / run["id"] / "pid").read_text())
    await asyncio.wait_for(lab._task, 10)
    assert (await lab.get(run["id"]))["status"] == "failed"
    assert process_is_gone(pid)


async def test_close_stops_the_active_run(tmp_path, fake_tumult):
    lab = DemoLab(tmp_path, fake_tumult)
    run = await lab.start("hang")
    await wait_for_file(tmp_path / run["id"] / "pid")
    await lab.close()
    assert (await lab.get(run["id"]))["status"] == "stopped"
    await lab.close()


async def test_the_history_limit_refuses_a_new_run_and_writes_nothing(
    tmp_path, fake_tumult
):
    lab = DemoLab(tmp_path / "data", fake_tumult)
    lab._records = {str(index): {} for index in range(MAX_RUNS)}
    with pytest.raises(RuntimeError, match="History limit"):
        await lab.start("steady")
    assert not list((tmp_path / "data").iterdir())
    # The refused run leaves the slot free for the next one.
    assert lab.slot.holder is None


async def test_labs_that_share_a_slot_run_one_experiment_at_a_time(
    tmp_path, fake_tumult
):
    slot = RunSlot()
    chaos = DemoLab(tmp_path / "chaos", fake_tumult, slot=slot, name="chaos lab")
    dr = DemoLab(tmp_path / "dr", fake_tumult, slot=slot, name="DR lab")
    run = await chaos.start("hang")
    await wait_for_file(tmp_path / "chaos" / run["id"] / "pid")
    with pytest.raises(LabBusy) as busy:
        await dr.start("steady")
    assert str(busy.value) == (
        "The chaos lab is running the lesson Hanging run. "
        "Wait until it ends, or stop it there."
    )
    assert dr.active_run_id is None
    assert not list((tmp_path / "dr").iterdir())
    await chaos.stop(run["id"])
    assert slot.holder is None
    second = await dr.start("steady")
    assert slot.holder == "DR lab"
    await dr._task
    assert (await dr.get(second["id"]))["status"] == "completed"
    assert slot.holder is None


async def test_a_run_that_cannot_start_on_disk_frees_the_shared_slot(
    tmp_path, fake_tumult
):
    slot = RunSlot()
    lab = DemoLab(tmp_path / "data", fake_tumult, slot=slot, name="chaos lab")
    (tmp_path / "data").chmod(0o500)
    try:
        with pytest.raises(PermissionError):
            await lab.start("steady")
    finally:
        (tmp_path / "data").chmod(0o700)
    assert slot.holder is None
    assert lab.active_run_id is None


async def test_a_lab_alone_has_a_slot_of_its_own(tmp_path, fake_tumult):
    first = DemoLab(tmp_path / "first", fake_tumult)
    second = DemoLab(tmp_path / "second", fake_tumult)
    assert first.slot is not second.slot
    run = await first.start("hang")
    other = await second.start("steady")
    await second._task
    assert (await second.get(other["id"]))["status"] == "completed"
    await first.stop(run["id"])


async def test_unfinished_runs_become_interrupted_after_a_restart(
    tmp_path, fake_tumult
):
    for name, status in [("a" * 32, "running"), ("b" * 32, "completed")]:
        (tmp_path / name).mkdir()
        (tmp_path / name / "run.json").write_text(
            json.dumps({"id": name, "status": status, "events": []})
        )
    lab = DemoLab(tmp_path, fake_tumult)
    await lab.initialize()
    interrupted = await lab.get("a" * 32)
    assert interrupted["status"] == "interrupted"
    assert interrupted["phase"] == "interrupted"
    assert interrupted["verdict"] == "inconclusive"
    assert interrupted["explanation"] == "The lab restarted before this run finished."
    assert interrupted["events"][-1]["message"] == "Interrupted by a restart."
    assert interrupted["finished_at"] is not None
    assert (await lab.get("b" * 32))["status"] == "completed"


async def test_foreign_or_corrupt_run_folders_are_ignored(tmp_path, fake_tumult):
    records = {
        "not-a-run-id": {"id": "not-a-run-id", "status": "completed", "events": []},
        "c" * 32: "{broken",
        "d" * 32: {"id": "e" * 32, "status": "completed", "events": []},
        "f" * 32: {"id": "f" * 32, "status": "completed", "events": "none"},
    }
    for name, value in records.items():
        (tmp_path / name).mkdir()
        (tmp_path / name / "run.json").write_text(
            value if isinstance(value, str) else json.dumps(value)
        )
    lab = DemoLab(tmp_path, fake_tumult)
    assert await lab.list_runs() == []
    assert await lab.get("missing") is None
    assert await lab.stop("missing") is None


async def test_history_is_newest_first_and_hands_out_copies(tmp_path, fake_tumult):
    lab = DemoLab(tmp_path, fake_tumult)
    first = await lab.start("steady")
    await lab._task
    second = await lab.start("steady")
    await lab._task
    history = await lab.list_runs()
    assert [run["id"] for run in history] == [second["id"], first["id"]]
    history[0]["title"] = "changed"
    assert (await lab.get(second["id"]))["title"] == "Steady service"


async def test_downloads_need_a_valid_run_id_and_an_existing_file(
    tmp_path, fake_tumult
):
    lab = DemoLab(tmp_path, fake_tumult)
    run_id = "a" * 32
    assert lab.journal_path("../../etc/passwd") is None
    assert lab.journal_path(run_id) is None
    (tmp_path / run_id).mkdir()
    (tmp_path / run_id / "journal.toon").write_text("status: completed\n")
    (tmp_path / run_id / "experiment.toon").write_text("title: demo\n")
    assert lab.journal_path(run_id) == tmp_path / run_id / "journal.toon"
    assert lab.experiment_path(run_id) == tmp_path / run_id / "experiment.toon"


async def test_tumult_readiness_reports_the_version_or_a_missing_binary(
    tmp_path, fake_tumult
):
    assert await DemoLab(tmp_path / "a", fake_tumult)._tumult_ready() == (
        True,
        "tumult 9.9.9",
    )
    missing = DemoLab(tmp_path / "b", str(tmp_path / "missing" / "tumult"))
    assert await missing._tumult_ready() == (False, None)


async def test_a_stalled_version_check_is_killed_and_reaped(
    tmp_path, fake_tumult, monkeypatch
):
    monkeypatch.setattr(runs, "VERSION_TIMEOUT_S", 0)
    assert await DemoLab(tmp_path, fake_tumult)._tumult_ready() == (False, None)


def test_atomic_json_keeps_the_previous_file_when_writing_fails(tmp_path):
    path = tmp_path / "evidence.json"
    atomic_json(path, {"healthy": True})
    with pytest.raises(ValueError):
        atomic_json(path, {"latency": float("nan")})
    assert json.loads(path.read_text()) == {"healthy": True}
    assert path.stat().st_mode & 0o777 == 0o600
    assert not list(tmp_path.glob("*.tmp"))


def test_control_token_reads_the_setup_file_and_refuses_a_short_one(
    tmp_path, monkeypatch
):
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_CONTROL_TOKEN", "short")
    with pytest.raises(RuntimeError, match="control credential"):
        control_token()
    token = "private" * 8
    path = tmp_path / "token"
    path.write_text(token + "\n")
    monkeypatch.setenv("LAB_CONTROL_TOKEN_FILE", str(path))
    assert control_token() == token


# A stand-in Tumult that keeps each `tools allow-host` call, with the HOME
# it got, and exits as the file allow-exit says; it keeps each `tools
# check-host` call and exits as check-exit says; any other call is a run.
ALLOWING_TUMULT = """#!{python}
import json, os, pathlib, sys
here = pathlib.Path(sys.argv[0]).resolve().parent
if sys.argv[1:3] == ["tools", "check-host"]:
    with (here / "checked").open("a") as out:
        out.write(json.dumps(sys.argv[1:]) + "\\n")
    if (here / "check-exit").exists():
        print("The tool policy /etc/tumult/tools.toon does not list "
              + sys.argv[3] + " for HTTP steps.", file=sys.stderr)
        raise SystemExit(int((here / "check-exit").read_text()))
    raise SystemExit(0)
if sys.argv[1:3] == ["tools", "allow-host"]:
    with (here / "allowed").open("a") as out:
        out.write(json.dumps([sys.argv[1:], os.environ.get("HOME")]) + "\\n")
    if (here / "allow-hang").exists():
        import time
        time.sleep(30)
    if (here / "allow-exit").exists():
        print("the policy can not be written", file=sys.stderr)
        raise SystemExit(int((here / "allow-exit").read_text()))
    raise SystemExit(0)
with (here / "ran").open("a") as out:
    out.write(json.dumps(sys.argv[1:]) + "\\n")
"""


def allowing_lab(tmp_path, **targets):
    binary = tmp_path / "bin" / "tumult"
    binary.parent.mkdir()
    binary.write_text(ALLOWING_TUMULT.format(python=sys.executable))
    binary.chmod(0o700)
    lab = DemoLab(tmp_path / "data", str(binary), targets=targets)
    lab.system_policy = tmp_path / "etc" / "tools.toon"
    home = tmp_path / "data" / "run"
    home.mkdir(mode=0o700)
    return lab, binary.parent, home


def calls(folder, name):
    path = folder / name
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines()]


async def test_a_run_may_send_the_token_to_each_target_of_the_lab_and_no_other(
    tmp_path,
):
    lab, bin_folder, home = allowing_lab(
        tmp_path,
        shop=Target("http://127.0.0.1:41234", "t"),
        payment=Target("http://chaos-target:5000/", "t"),
        again=Target("http://127.0.0.1:41234/admin", "t"),
        plain=Target("http://orders", "t"),
    )
    await lab._run_tumult(["run", "x"], cwd=home, env={"HOME": str(home)}, timeout_s=10)
    policy = str(home / ".tumult" / "tools.toon")
    assert calls(bin_folder, "allowed") == [
        [["tools", "allow-host", host, "--policy", policy], str(home)]
        for host in ("127.0.0.1:41234", "chaos-target:5000", "orders:80")
    ]
    assert calls(bin_folder, "ran") == [["run", "x"]]


async def test_a_gameday_run_may_send_the_token_too_and_other_commands_write_nothing(
    tmp_path,
):
    lab, bin_folder, home = allowing_lab(tmp_path, shop=Target("http://shop:5000", "t"))
    await lab._run_tumult(
        ["slo", "check"], cwd=home, env={"HOME": str(home)}, timeout_s=10
    )
    assert calls(bin_folder, "allowed") == []
    await lab._run_tumult(
        ["gameday", "run", "x"], cwd=home, env={"HOME": str(home)}, timeout_s=10
    )
    assert [call[0][2] for call in calls(bin_folder, "allowed")] == ["shop:5000"]


async def test_the_lab_writes_no_policy_while_the_system_has_one_but_asks_it(
    tmp_path,
):
    lab, bin_folder, home = allowing_lab(tmp_path, shop=Target("http://shop:5000", "t"))
    lab.system_policy.parent.mkdir()
    lab.system_policy.write_text("http_hosts[1]: shop:5000\n")
    await lab._run_tumult(["run", "x"], cwd=home, env={"HOME": str(home)}, timeout_s=10)
    assert calls(bin_folder, "allowed") == []
    assert calls(bin_folder, "checked") == [["tools", "check-host", "shop:5000"]]
    assert calls(bin_folder, "ran") == [["run", "x"]]


async def test_a_system_policy_without_a_target_stops_the_run_and_says_how_to_add_it(
    tmp_path,
):
    lab, bin_folder, home = allowing_lab(tmp_path, shop=Target("http://shop:5000", "t"))
    lab.system_policy.parent.mkdir()
    lab.system_policy.write_text("")
    (bin_folder / "check-exit").write_text("1")
    with pytest.raises(OSError) as refused:
        await lab._run_tumult(
            ["run", "x"], cwd=home, env={"HOME": str(home)}, timeout_s=10
        )
    said = str(refused.value)
    assert "shop:5000" in said
    assert f"tumult tools allow-host shop:5000 --policy {lab.system_policy}" in said
    assert calls(bin_folder, "allowed") == []
    assert calls(bin_folder, "ran") == []


async def test_a_policy_tumult_does_not_write_stops_the_run_before_it_starts(
    tmp_path,
):
    lab, bin_folder, home = allowing_lab(tmp_path, shop=Target("http://shop:5000", "t"))
    (bin_folder / "allow-exit").write_text("1")
    with pytest.raises(OSError, match="shop:5000.*the policy can not be written"):
        await lab._run_tumult(
            ["run", "x"], cwd=home, env={"HOME": str(home)}, timeout_s=10
        )
    assert calls(bin_folder, "ran") == []


async def test_a_lab_without_targets_writes_no_policy(tmp_path):
    lab, bin_folder, home = allowing_lab(tmp_path)
    await lab._run_tumult(["run", "x"], cwd=home, env={"HOME": str(home)}, timeout_s=10)
    assert calls(bin_folder, "allowed") == []


async def test_a_policy_tumult_does_not_write_in_time_stops_the_run(
    tmp_path, monkeypatch
):
    monkeypatch.setattr(runs, "POLICY_TIMEOUT_S", 0.3)
    lab, bin_folder, home = allowing_lab(tmp_path, shop=Target("http://shop:5000", "t"))
    (bin_folder / "allow-hang").write_text("")
    with pytest.raises(OSError, match="shop:5000: it took too long"):
        await lab._run_tumult(
            ["run", "x"], cwd=home, env={"HOME": str(home)}, timeout_s=10
        )
    assert calls(bin_folder, "ran") == []


@pytest.mark.parametrize(
    "url,host",
    [
        ("http://shop:5000", "shop:5000"),
        ("http://shop", "shop:80"),
        ("https://shop", "shop:443"),
        ("https://127.0.0.1:8443/", "127.0.0.1:8443"),
    ],
)
def test_the_host_of_a_target_has_the_port_of_its_scheme_when_it_names_none(url, host):
    assert target_host(url) == host
