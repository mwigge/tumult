"""The labs shell of the demo stack: its home page, and the chaos lab at /chaos/."""

import importlib.util
import json
import sys
import threading
import urllib.request
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from labkit.shell import WEB_DIR
from labkit.table import load_table

REPO = Path(__file__).resolve().parents[3]
CHAOS = REPO / "chaos-lab"
PERF = REPO / "perf-lab" / "perflab"
DR = REPO / "dr-lab" / "drlab"
RESILIENCE = REPO / "resilience-lab" / "reslab"
# The lab table of the stack, which the shell reads.
TABLE = REPO / "labs/labs.json"
FAKE_TUMULT = '#!{python}\nimport sys\nprint("tumult 3.1.1")\n'
# A Tumult whose run lasts until the lab stops it.
SLOW_TUMULT = (
    "#!{python}\nimport sys, time\n"
    "if sys.argv[1:] == ['--version']:\n"
    "    print('tumult 3.1.1')\n"
    "    raise SystemExit(0)\n"
    "time.sleep(60)\n"
)
TOKEN = "private-integration-control-token"


@pytest.fixture
def shell(tmp_path, monkeypatch):
    """The app the labs image serves, with the settings the compose file gives
    it. Nothing listens on the target port, so the target reads unhealthy."""
    binary = tmp_path / "tumult"
    binary.write_text(FAKE_TUMULT.format(python=sys.executable))
    binary.chmod(0o700)
    monkeypatch.setenv("LAB_CONTROL_TOKEN", "private" * 8)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_TARGET_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_DATA_DIR", str(tmp_path / "data" / "chaos"))
    monkeypatch.setenv("LAB_SHOP_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(tmp_path / "data" / "perf"))
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(tmp_path / "data" / "dr"))
    monkeypatch.setenv("LAB_RESILIENCE_DATA_DIR", str(tmp_path / "data" / "res"))
    for name in ("LAB_DR_ORDERS_URL", "LAB_PG_PRIMARY_URL", "LAB_PG_STANDBY_URL"):
        monkeypatch.setenv(name, "http://127.0.0.1:1")
    monkeypatch.setenv("TUMULT_BIN", str(binary))
    from labs_app import app

    with TestClient(app, base_url="http://localhost:8088") as client:
        yield client


def test_the_home_page_starts_with_the_tour_then_lists_the_labs(shell):
    assert shell.get("/").text == (WEB_DIR / "home.html").read_text()
    labs = shell.get("/api/labs").json()
    assert labs["running"] is None
    assert [(lab["path"], lab["title"], lab["start"]) for lab in labs["labs"]] == [
        ("tour/", "Tour", True),
        ("chaos/", "Chaos lab", False),
        ("perf/", "Performance lab", False),
        ("dr/", "DR lab", False),
        ("resilience/", "Resilience lab", False),
    ]


def test_the_dr_lab_answers_at_dr_with_its_page_its_lessons_and_its_reset(shell):
    assert shell.get("/dr/").text == (DR / "web" / "index.html").read_text()
    assert shell.get("/dr/dr.js").status_code == 200
    assert shell.get("/dr/kit/reset.js").status_code == 200
    listed = shell.get("/dr/api/lessons").json()
    assert listed["lab"] == "dr"
    assert [item["id"] for item in listed["lessons"]] == [
        "backup-restore",
        "rto-rpo",
        "missed-target",
        "switchover",
        "failover",
        "manual-drill",
        "auditor",
    ]
    # Nothing listens on the ports of the pair in the test, so it reads down.
    status = shell.get("/dr/api/status").json()
    assert status["engine"]["available"] is True
    assert status["target"] == {"healthy": False}
    assert shell.get("/dr/api/pair").json()["primary"]["state"] == "unknown"
    plan = shell.get("/dr/api/reset").json()
    assert (plan["calls"], plan["hard"]) == (4, "make lab-reset LAB=dr")


def test_the_resilience_lab_answers_at_resilience_with_its_lesson_and_its_reset(
    shell,
):
    assert shell.get("/resilience/").text == (
        (RESILIENCE / "web" / "index.html").read_text()
    )
    assert shell.get("/resilience/resilience.js").status_code == 200
    listed = shell.get("/resilience/api/lessons").json()
    assert listed["lab"] == "resilience"
    assert [item["id"] for item in listed["lessons"]] == [
        "payday-failover",
        "slow-third-party",
        "timeout-and-fallback",
        "the-gameday",
        "read-the-evidence",
        "budget-to-evidence",
    ]
    # Nothing listens on the ports of the targets in the test.
    status = shell.get("/resilience/api/status").json()
    assert status["engine"]["available"] is True
    assert status["target"] == {"healthy": False}
    targets = shell.get("/resilience/api/targets").json()
    assert targets["shop"]["answers"] is False
    assert targets["payment"]["answers"] is False
    # Reset puts the shop alone again, ends a fault of the payment provider
    # as the chaos lab does, and resets the pair as the DR lab does.
    plan = shell.get("/resilience/api/reset").json()
    assert (plan["calls"], plan["hard"]) == (6, "make lab-reset LAB=resilience")


def test_the_performance_lab_answers_at_perf_with_its_page_and_lessons(shell):
    assert shell.get("/perf/").text == (PERF / "web" / "index.html").read_text()
    assert shell.get("/perf/perf.js").status_code == 200
    lessons = json.loads((PERF / "lessons.json").read_text())["lessons"]
    listed = shell.get("/perf/api/lessons").json()
    assert listed["lab"] == "perf"
    assert [item["id"] for item in listed["lessons"]] == [
        lesson["id"] for lesson in lessons
    ]
    # Nothing listens on the shop port of the test, so the shop reads down.
    status = shell.get("/perf/api/status").json()
    assert status["engine"]["available"] is True
    assert status["target"] == {"healthy": False}
    assert shell.get("/perf/api/shop").json()["healthy"] is False


@pytest.fixture
def fresh_import():
    """Import labs_app again, so it reads the environment of the test."""
    sys.modules.pop("labs_app", None)
    yield
    sys.modules.pop("labs_app", None)


def test_the_home_page_links_to_the_krönika_of_the_stack(
    tmp_path, monkeypatch, fresh_import
):
    token = tmp_path / "lab-runner.token"
    token.write_text("kro_lab_runner_token_of_the_shell_test\n")
    monkeypatch.setenv("LAB_DAEMON_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_DAEMON_TOKEN_FILE", str(token))
    monkeypatch.setenv("LAB_KRONIKA_URL", "http://localhost:24318/")
    monkeypatch.setenv("LAB_CONTROL_TOKEN", "private" * 8)
    monkeypatch.setenv("LAB_DATA_DIR", str(tmp_path / "data" / "chaos"))
    monkeypatch.setenv("LAB_SHOP_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(tmp_path / "data" / "perf"))
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(tmp_path / "data" / "dr"))
    monkeypatch.setenv("LAB_RESILIENCE_DATA_DIR", str(tmp_path / "data" / "res"))
    from labs_app import app

    with TestClient(app, base_url="http://localhost:8088") as client:
        assert client.get("/api/labs").json()["kronika"] == "http://localhost:24318"
        status = client.get("/tour/api/status").json()
        # Nothing answers at the Krönika of the test, so no password is known.
        assert client.get("/api/sign-in").json() == {"password": None}
    assert status["kronika"] == "http://localhost:24318"


def write_table(tmp_path, monkeypatch, change) -> None:
    """Give the shell the lab table of the stack, as `change` changes it."""
    table = json.loads(TABLE.read_text())
    change(table["labs"])
    path = tmp_path / "labs.json"
    path.write_text(json.dumps(table))
    monkeypatch.setenv("LAB_TABLE", str(path))
    monkeypatch.setenv("LAB_CONTROL_TOKEN", "private" * 8)
    monkeypatch.setenv("LAB_DATA_DIR", str(tmp_path / "data" / "chaos"))
    monkeypatch.setenv("LAB_SHOP_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(tmp_path / "data" / "perf"))
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(tmp_path / "data" / "dr"))
    monkeypatch.setenv("LAB_RESILIENCE_DATA_DIR", str(tmp_path / "data" / "res"))


def test_the_shell_hosts_the_labs_of_the_table_at_their_paths_in_its_order(
    tmp_path, monkeypatch, fresh_import
):
    def reversed_with_chaos_at_another_path(labs):
        labs.reverse()
        next(lab for lab in labs if lab["id"] == "chaos")["path"] = "break-it"

    write_table(tmp_path, monkeypatch, reversed_with_chaos_at_another_path)
    from labs_app import app

    with TestClient(app, base_url="http://localhost:8088") as client:
        listed = client.get("/api/labs").json()["labs"]
        assert [(lab["path"], lab["title"]) for lab in listed] == [
            ("resilience/", "Resilience lab"),
            ("dr/", "DR lab"),
            ("perf/", "Performance lab"),
            ("break-it/", "Chaos lab"),
            ("tour/", "Tour"),
        ]
        assert client.get("/break-it/api/scenarios").status_code == 200
        assert client.get("/chaos/").status_code == 404


def test_a_table_with_a_lab_the_image_does_not_have_stops_the_shell(
    tmp_path, monkeypatch, fresh_import
):
    def add_a_gameday_lab(labs):
        labs.append(
            {
                **labs[1],
                "id": "gameday",
                "path": "gameday",
                "services": ["gameday-target"],
            }
        )
        labs[-1]["reset"] = []

    write_table(tmp_path, monkeypatch, add_a_gameday_lab)
    with pytest.raises(ValueError) as error:
        importlib.import_module("labs_app")
    assert str(error.value) == (
        "The lab table names the lab gameday, and the labs image has no such "
        "lab. The labs of the image: tour, chaos, perf, dr, resilience."
    )


def test_a_broken_table_stops_the_shell_and_names_the_broken_field(
    tmp_path, monkeypatch, fresh_import
):
    write_table(tmp_path, monkeypatch, lambda labs: labs[1].update(kind="robot"))
    with pytest.raises(ValueError) as error:
        importlib.import_module("labs_app")
    assert "- labs[1].kind: must be one of kit, tour" in str(error.value)


def test_the_image_has_an_app_for_each_lab_of_the_table_and_no_other():
    from labs_app import HOSTED

    assert list(HOSTED) == list(load_table(TABLE).ids)


def test_the_tour_answers_at_tour_with_its_lessons(shell):
    assert shell.get("/tour/").status_code == 200
    lessons = shell.get("/tour/api/lessons").json()["lessons"]
    assert lessons[0]["id"] == "first-run"
    # The test gives the labs no tumult-mcp.
    status = shell.get("/tour/api/status").json()
    assert status["mcp"]["ready"] is False


def test_the_chaos_lab_answers_at_chaos_with_its_own_page_and_lessons(shell):
    assert shell.get("/chaos/").text == (CHAOS / "web" / "index.html").read_text()
    assert shell.get("/chaos/guide.html").status_code == 200
    assert shell.get("/chaos/app.js").status_code == 200
    assert shell.get("/chaos/kit/shell.js").text == (WEB_DIR / "shell.js").read_text()
    lessons = json.loads((CHAOS / "agent" / "lessons.json").read_text())["lessons"]
    scenarios = shell.get("/chaos/api/scenarios").json()
    assert sorted(item["id"] for item in scenarios) == sorted(
        lesson["id"] for lesson in lessons
    )


def test_the_chaos_lab_runs_tumult_of_the_image_and_keeps_its_runs_apart(
    shell, tmp_path
):
    status = shell.get("/chaos/api/status").json()
    assert status["engine"] == {"available": True, "version": "tumult 3.1.1"}
    assert status["target"] == {"healthy": False}
    assert (tmp_path / "data" / "chaos").is_dir()


def test_the_image_answers_its_health_check(shell):
    assert shell.get("/api/health").json() == {"status": "ok"}


@pytest.fixture
def target():
    """The teaching API of the chaos lab, the one chaos-target runs."""
    spec = importlib.util.spec_from_file_location(
        "chaos_target", CHAOS / "targets" / "api" / "app.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    server = module.make_server("127.0.0.1", 0, TOKEN)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    yield f"http://127.0.0.1:{server.server_port}"
    server.shutdown()
    server.server_close()


def test_a_run_of_the_chaos_lab_holds_the_one_run_of_the_shell(
    tmp_path, monkeypatch, target
):
    binary = tmp_path / "tumult"
    binary.write_text(SLOW_TUMULT.format(python=sys.executable))
    binary.chmod(0o700)
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_TARGET_URL", target)
    monkeypatch.setenv("LAB_DATA_DIR", str(tmp_path / "data" / "chaos"))
    monkeypatch.setenv("LAB_SHOP_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(tmp_path / "data" / "perf"))
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(tmp_path / "data" / "dr"))
    monkeypatch.setenv("LAB_RESILIENCE_DATA_DIR", str(tmp_path / "data" / "res"))
    monkeypatch.setenv("TUMULT_BIN", str(binary))
    from labs_app import app

    with TestClient(app, base_url="http://localhost:8088") as client:
        assert client.get("/chaos/api/status").json()["target"] == {"healthy": True}
        run = client.post(
            "/chaos/api/runs", json={"scenario_id": "latency", "armed": True}
        )
        assert run.status_code == 202
        assert client.get("/api/labs").json()["running"] == "chaos lab"
        client.get("/perf/api/status")
        busy = client.post("/perf/api/lessons/baseline/runs", json={"choice": 1})
        assert (busy.status_code, busy.json()["detail"]) == (
            409,
            "The chaos lab is running the lesson Slow responses. Wait until it "
            "ends, or stop it there.",
        )
        stopped = client.post(f"/chaos/api/runs/{run.json()['id']}/stop", json={})
        assert stopped.json()["status"] == "stopped"
        assert client.get("/api/labs").json()["running"] is None


def target_call(target, path, body=None):
    """A call to the chaos target as its control client: the answer as JSON."""
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(target + path, data=data)
    if body is not None:
        request.add_header("Authorization", f"Bearer {TOKEN}")
        request.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(request, timeout=5) as answer:
        return json.loads(answer.read())


def test_reset_on_the_chaos_page_takes_the_fault_off_the_chaos_target(
    tmp_path, monkeypatch, target
):
    binary = tmp_path / "tumult"
    binary.write_text(FAKE_TUMULT.format(python=sys.executable))
    binary.chmod(0o700)
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_TARGET_URL", target)
    monkeypatch.setenv("LAB_DATA_DIR", str(tmp_path / "data" / "chaos"))
    monkeypatch.setenv("LAB_SHOP_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(tmp_path / "data" / "perf"))
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(tmp_path / "data" / "dr"))
    monkeypatch.setenv("LAB_RESILIENCE_DATA_DIR", str(tmp_path / "data" / "res"))
    monkeypatch.setenv("TUMULT_BIN", str(binary))
    from labs_app import app

    with TestClient(app, base_url="http://localhost:8088") as client:
        target_call(target, "/fault", {"fault": "latency", "duration_s": 15})
        assert target_call(target, "/health")["fault"] == "latency"
        assert client.get("/chaos/api/reset").json()["calls"] == 1
        done = client.post("/chaos/api/reset", json={})
        assert done.status_code == 200
        assert done.json()["message"] == "Reset done: chaos-target took the reset."
        assert target_call(target, "/health")["fault"] is None
        # The tour has no target to reset: its page names the hard reset.
        tour = client.get("/tour/api/reset").json()
        assert (tour["calls"], tour["hard"]) == (0, "make lab-reset LAB=tour")
