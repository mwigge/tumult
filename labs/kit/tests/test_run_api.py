"""Run routes: start with consent, follow, stop and download one run."""

import time

import pytest
from conftest import DemoLab, make_app
from fastapi.testclient import TestClient

from labkit.runs import MAX_RUNS, RunSlot


@pytest.fixture
def lab(tmp_path, fake_tumult):
    engine = DemoLab(tmp_path / "data", fake_tumult)
    app = make_app(engine, tmp_path / "web")
    with TestClient(app, base_url="http://localhost:8089") as client:
        client.get("/api/status")
        yield client, engine


def wait_until_finished(client, run_id):
    for _ in range(500):
        run = client.get(f"/api/runs/{run_id}").json()
        if run["finished_at"]:
            return run
        time.sleep(0.02)
    pytest.fail("The run never finished")


def test_status_reports_the_engine_the_target_and_the_tutor(lab):
    client, _ = lab
    status = client.get("/api/status").json()
    assert status["engine"] == {"available": True, "version": "tumult 9.9.9"}
    assert status["target"] == {"healthy": True}
    assert status["active_run_id"] is None
    assert status["provider"]["configured"] is False
    assert status["mode"] == "local-lab"


def test_lessons_come_from_the_engine(lab):
    client, engine = lab
    assert client.get("/api/scenarios").json() == engine.scenarios()


def test_a_run_starts_only_with_explicit_consent(lab):
    client, _ = lab
    unarmed = client.post("/api/runs", json={"scenario_id": "steady"})
    assert unarmed.status_code == 403
    assert unarmed.json() == {"detail": "Arm the lab to run the selected experiment."}
    loose = client.post("/api/runs", json={"scenario_id": "steady", "armed": "true"})
    assert loose.status_code == 422
    extra = client.post(
        "/api/runs", json={"scenario_id": "steady", "armed": True, "cmd": "rm"}
    )
    assert extra.status_code == 422
    assert client.get("/api/runs").json() == []
    started = client.post("/api/runs", json={"scenario_id": "steady", "armed": True})
    assert started.status_code == 202
    assert started.json()["scenario_id"] == "steady"


def test_unknown_lessons_and_a_busy_lab_answer_clearly(lab):
    client, _ = lab
    unknown = client.post("/api/runs", json={"scenario_id": "nope", "armed": True})
    assert unknown.status_code == 400
    assert unknown.json() == {"detail": "Choose a scenario from the lesson catalog."}
    client.post("/api/runs", json={"scenario_id": "hang", "armed": True})
    busy = client.post("/api/runs", json={"scenario_id": "steady", "armed": True})
    assert busy.status_code == 409
    assert busy.json() == {
        "detail": "The lab is running the lesson Hanging run. "
        "Wait until it ends, or stop it there."
    }


def test_a_full_history_says_so_when_a_run_is_refused(lab):
    client, engine = lab
    engine._records = {str(index): {} for index in range(MAX_RUNS)}
    full = client.post("/api/runs", json={"scenario_id": "steady", "armed": True})
    assert full.status_code == 409
    assert full.json() == {
        "detail": "History limit reached (200 runs). "
        "Export evidence before resetting lab storage."
    }


def test_a_run_the_lab_cannot_start_says_what_to_check(lab, monkeypatch):
    client, engine = lab

    async def broken(scenario_id, estimate=None):
        raise RuntimeError("an inner reason the learner cannot act on")

    monkeypatch.setattr(engine, "start", broken)
    refused = client.post("/api/runs", json={"scenario_id": "steady", "armed": True})
    assert refused.status_code == 409
    assert refused.json() == {
        "detail": "The lab could not start the run. Check that Tumult and the "
        "target are ready at the top of the page, then try again."
    }


def test_a_run_of_another_lab_names_that_lab(tmp_path, fake_tumult):
    slot = RunSlot()
    chaos = DemoLab(tmp_path / "chaos", fake_tumult, slot=slot, name="chaos lab")
    dr = DemoLab(tmp_path / "dr", fake_tumult, slot=slot, name="DR lab")
    with (
        TestClient(
            make_app(chaos, tmp_path / "web"), base_url="http://localhost"
        ) as first,
        TestClient(
            make_app(dr, tmp_path / "web"), base_url="http://localhost"
        ) as second,
    ):
        first.get("/api/status")
        second.get("/api/status")
        first.post("/api/runs", json={"scenario_id": "hang", "armed": True})
        busy = second.post("/api/runs", json={"scenario_id": "steady", "armed": True})
    assert busy.status_code == 409
    assert busy.json() == {
        "detail": "The chaos lab is running the lesson Hanging run. "
        "Wait until it ends, or stop it there."
    }


def test_a_finished_run_can_be_followed_and_downloaded(lab):
    client, _ = lab
    run = client.post("/api/runs", json={"scenario_id": "steady", "armed": True}).json()
    finished = wait_until_finished(client, run["id"])
    assert finished["status"] == "completed"
    assert client.get("/api/runs").json()[0]["id"] == run["id"]
    exported = client.get(f"/api/runs/{run['id']}/export")
    assert exported.json() == {"format": "demo-lab/v1", "run": finished}
    assert exported.headers["content-disposition"] == (
        f'attachment; filename="demo-lab-{run["id"]}.json"'
    )
    journal = client.get(f"/api/runs/{run['id']}/journal")
    assert journal.text == "status: completed\nexperiment_id: run-of-steady\n"
    assert journal.headers["content-disposition"] == (
        f'attachment; filename="tumult-{run["id"]}.toon"'
    )
    experiment = client.get(f"/api/runs/{run['id']}/experiment")
    assert experiment.text == "steady"
    assert experiment.headers["content-disposition"] == (
        f'attachment; filename="experiment-{run["id"]}.toon"'
    )


@pytest.mark.parametrize(
    "outcome,accuracy", [("unaffected", 1.0), ("deviated", 0.0)], ids=["right", "wrong"]
)
def test_a_prediction_goes_into_the_experiment_and_the_journal_judges_it(
    lab, outcome, accuracy
):
    client, _ = lab
    started = client.post(
        "/api/runs",
        json={
            "scenario_id": "steady",
            "armed": True,
            "estimate": {"expected_outcome": outcome},
        },
    )
    assert started.status_code == 202
    assert started.json()["estimate"] == {"expected_outcome": outcome, "accuracy": None}
    finished = wait_until_finished(client, started.json()["id"])
    experiment = client.get(f"/api/runs/{finished['id']}/experiment").text
    assert experiment == f"steady\nestimate:\n  expected_outcome: {outcome}\n"
    # The journal holds the estimate and how Tumult judged it.
    assert finished["estimate"] == {"expected_outcome": outcome, "accuracy": accuracy}


def test_a_run_with_no_prediction_has_no_estimate(lab):
    client, _ = lab
    run = client.post("/api/runs", json={"scenario_id": "steady", "armed": True}).json()
    assert run["estimate"] is None
    assert wait_until_finished(client, run["id"])["estimate"] is None


@pytest.mark.parametrize(
    "estimate",
    [
        {"expected_outcome": "broken"},
        {"expected_outcome": "deviated", "rationale": "a guess"},
        "deviated",
    ],
    ids=["unknown-outcome", "other-field", "not-an-object"],
)
def test_a_prediction_tumult_does_not_take_starts_no_run(lab, estimate):
    client, _ = lab
    refused = client.post(
        "/api/runs", json={"scenario_id": "steady", "armed": True, "estimate": estimate}
    )
    assert refused.status_code == 422
    assert client.get("/api/runs").json() == []


def test_missing_downloads_say_they_are_not_ready(lab, tmp_path):
    client, _ = lab
    run_id = "a" * 32
    folder = tmp_path / "data" / run_id
    folder.mkdir(parents=True)
    (folder / "run.json").write_text(
        '{"id": "' + run_id + '", "status": "completed", "events": []}'
    )
    client.app.state.engine._load()
    assert client.get(f"/api/runs/{run_id}").status_code == 200
    journal = client.get(f"/api/runs/{run_id}/journal")
    assert journal.status_code == 404
    assert journal.json() == {"detail": "The Tumult journal is not available yet."}
    experiment = client.get(f"/api/runs/{run_id}/experiment")
    assert experiment.status_code == 404
    assert experiment.json() == {
        "detail": "The experiment definition is not available yet."
    }


@pytest.mark.parametrize("suffix", ["", "/export", "/journal", "/experiment"])
@pytest.mark.parametrize("run_id", ["unknown", "bad%20id", "x" * 81])
def test_unknown_or_malformed_run_ids_answer_not_found(lab, suffix, run_id):
    client, _ = lab
    response = client.get(f"/api/runs/{run_id}{suffix}")
    assert response.status_code == 404
    assert response.json() == {"detail": "Run not found."}


@pytest.mark.parametrize("failure", [KeyError("gone"), ValueError("bad")])
def test_an_engine_lookup_error_answers_not_found(lab, monkeypatch, failure):
    client, engine = lab

    async def broken(_run_id):
        raise failure

    monkeypatch.setattr(engine, "get", broken)
    assert client.get("/api/runs/" + "a" * 32).status_code == 404


def test_stop_ends_the_active_run_and_frees_the_lab(lab):
    client, _ = lab
    run = client.post("/api/runs", json={"scenario_id": "hang", "armed": True}).json()
    assert client.get("/api/status").json()["active_run_id"] == run["id"]
    stopped = client.post(f"/api/runs/{run['id']}/stop", json={})
    assert stopped.json()["status"] == "stopped"
    assert client.get("/api/status").json()["active_run_id"] is None
    assert client.post("/api/runs/unknown/stop", json={}).status_code == 404
