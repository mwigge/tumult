"""The web shell: shared page assets at /kit, the lab page at /, and the one
app that hosts every lab under a path of its own."""

import json
import re

import pytest
from conftest import DemoLab, make_app
from fastapi import FastAPI
from fastapi.testclient import TestClient

from labkit.shell import WEB_DIR, Lab, create_shell

LAB_PAGE = '<link rel="stylesheet" href="kit/shell.css" /><h1>Demo lab</h1>'


@pytest.fixture
def client(tmp_path, fake_tumult):
    web = tmp_path / "web"
    (web / "kit").mkdir(parents=True)
    (web / "index.html").write_text("<h1>Demo lab</h1>")
    (web / "kit" / "shell.js").write_text("lab copy must not win")
    engine = DemoLab(tmp_path / "data", fake_tumult)
    with TestClient(make_app(engine, web), base_url="http://localhost:8089") as client:
        yield client


@pytest.mark.parametrize(
    "name,kind", [("shell.js", "text/javascript"), ("shell.css", "text/css")]
)
def test_the_shared_shell_assets_are_served_from_the_kit(client, name, kind):
    response = client.get(f"/kit/{name}")
    assert response.status_code == 200
    assert response.headers["content-type"].startswith(kind)
    assert response.text == (WEB_DIR / name).read_text()
    assert response.headers["x-content-type-options"] == "nosniff"


def test_the_lab_page_is_served_at_the_root(client):
    assert client.get("/").text == "<h1>Demo lab</h1>"
    assert client.get("/kit/missing.js").status_code == 404


def test_a_lab_without_a_web_folder_still_serves_the_shell(tmp_path, fake_tumult):
    engine = DemoLab(tmp_path / "data", fake_tumult)
    app = make_app(engine, tmp_path / "no-web")
    with TestClient(app, base_url="http://localhost:8089") as client:
        assert client.get("/kit/shell.css").status_code == 200
        assert client.get("/").status_code == 404


def test_the_shell_module_exports_what_a_lab_page_imports():
    source = (WEB_DIR / "shell.js").read_text()
    exported = set(
        re.findall(r"^export (?:async )?(?:function|const) ([\w$]+)", source, re.M)
    )
    assert exported == {
        "$",
        "api",
        "node",
        "notice",
        "formatTime",
        "readable",
        "isActive",
        "markStep",
        "renderSteps",
        "withLabLink",
        "inLabsShell",
        "renderLessons",
        "renderReadLesson",
        "renderSloCheck",
        "createTutor",
    }
    assert "innerHTML" not in source
    assert "localStorage" not in source


def test_no_page_of_the_kit_names_an_absolute_address_of_its_own():
    """A page of the kit works under any path: `/` alone, or `/chaos/` in
    the shell. So it names its assets and its API relative to the page."""
    absolute = re.compile(
        r"""["'`]/(?:api|kit)\b|(?:href|src)=["']/(?!/)|from\s+["']/"""
    )
    for page in sorted(WEB_DIR.iterdir()):
        if page.suffix not in {".html", ".js"}:
            continue
        with open(page) as source:
            for number, line in enumerate(source, 1):
                assert not absolute.search(line), f"{page.name}:{number}: {line}"


def write_run(folder, run_id, status):
    (folder / run_id).mkdir(parents=True)
    (folder / run_id / "run.json").write_text(
        json.dumps({"id": run_id, "status": status, "events": []})
    )


@pytest.fixture
def shell(tmp_path, fake_tumult):
    return make_shell(tmp_path, fake_tumult)


def make_shell(tmp_path, fake_tumult):
    """A chaos lab and a DR lab in one shell, as the labs image hosts its labs."""
    web = tmp_path / "web"
    web.mkdir()
    (web / "index.html").write_text(LAB_PAGE)
    engines = {}

    def lab(path, title, name):
        def make(slot):
            engines[path] = DemoLab(tmp_path / path, fake_tumult, slot=slot, name=name)
            return make_app(engines[path], web)

        return Lab(path, title, f"Learn with the {name}.", make)

    app = create_shell(
        [lab("chaos", "Chaos lab", "chaos lab"), lab("dr", "DR lab", "DR lab")]
    )
    return app, engines


@pytest.fixture
def labs(shell):
    app, engines = shell
    with TestClient(app, base_url="http://localhost:8088") as client:
        client.get("/chaos/api/status")
        client.get("/dr/api/status")
        yield client, engines


def test_the_home_page_lists_every_lab_of_the_shell(labs):
    client, _ = labs
    home = client.get("/")
    assert home.status_code == 200
    assert home.headers["content-type"].startswith("text/html")
    assert home.text == (WEB_DIR / "home.html").read_text()
    assert client.get("/api/labs").json() == {
        "labs": [
            {
                "path": "chaos/",
                "title": "Chaos lab",
                "summary": "Learn with the chaos lab.",
                "start": False,
            },
            {
                "path": "dr/",
                "title": "DR lab",
                "summary": "Learn with the DR lab.",
                "start": False,
            },
        ],
        "running": None,
        "kronika": None,
    }
    assert client.get("/kit/home.js").status_code == 200


def test_the_home_page_names_the_lab_to_start_with_and_where_krönika_is():
    tour = Lab("tour", "Tour", "Start here.", lambda _slot: FastAPI(), start=True)
    chaos = Lab("chaos", "Chaos lab", "Break a small API.", lambda _slot: FastAPI())
    app = create_shell([tour, chaos], kronika_url="http://localhost:14318")
    with TestClient(app, base_url="http://localhost:8088") as client:
        shell = client.get("/api/labs").json()
    assert [(lab["path"], lab["start"]) for lab in shell["labs"]] == [
        ("tour/", True),
        ("chaos/", False),
    ]
    assert shell["kronika"] == "http://localhost:14318"


@pytest.mark.parametrize("password", ["admin", None])
def test_the_shell_says_how_a_person_signs_in_to_the_krönika_of_the_stack(password):
    app = create_shell(
        [], kronika_url="http://localhost:14318", password=lambda: password
    )
    with TestClient(app, base_url="http://localhost:8088") as client:
        assert client.get("/api/sign-in").json() == {"password": password}


def test_a_shell_with_no_krönika_has_no_sign_in(labs):
    client, _ = labs
    assert client.get("/api/sign-in").status_code == 404


def test_the_shell_has_one_lab_to_start_with_at_most():
    labs = [
        Lab(path, "Lab", "A lab.", lambda _slot: FastAPI(), start=True)
        for path in ("tour", "chaos")
    ]
    with pytest.raises(ValueError, match="one lab to start with"):
        create_shell(labs)


def test_each_lab_answers_under_its_own_path(labs):
    client, engines = labs
    assert client.get("/chaos/").text == LAB_PAGE
    shell_js = client.get("/chaos/kit/shell.js")
    assert shell_js.text == (WEB_DIR / "shell.js").read_text()
    status = client.get("/chaos/api/status").json()
    assert status["engine"] == {"available": True, "version": "tumult 9.9.9"}
    assert client.get("/dr/api/scenarios").json() == engines["dr"].scenarios()
    assert client.get("/missing/").status_code == 404


def test_each_lab_of_the_shell_keeps_a_session_of_its_own(shell):
    app, _ = shell
    with TestClient(app, base_url="http://localhost:8088") as client:
        chaos = client.get("/chaos/api/status").headers["set-cookie"]
        dr = client.get("/dr/api/status").headers["set-cookie"]
        assert "Path=/chaos;" in chaos
        assert "Path=/dr;" in dr
        # Both labs name the cookie demo_session, and each still knows its own.
        run = client.post(
            "/chaos/api/runs", json={"scenario_id": "steady", "armed": True}
        )
        assert run.status_code == 202


def test_a_lab_path_without_its_slash_moves_to_the_lab(labs):
    client, _ = labs
    moved = client.get("/chaos", follow_redirects=False)
    assert moved.status_code == 307
    assert moved.headers["location"] == "http://localhost:8088/chaos/"


def test_one_experiment_runs_at_a_time_across_the_shell(labs):
    client, _ = labs
    run = client.post("/chaos/api/runs", json={"scenario_id": "hang", "armed": True})
    assert run.status_code == 202
    assert client.get("/api/labs").json()["running"] == "chaos lab"
    busy = client.post("/dr/api/runs", json={"scenario_id": "steady", "armed": True})
    assert busy.status_code == 409
    assert busy.json() == {
        "detail": "The chaos lab is running the lesson Hanging run. "
        "Wait until it ends, or stop it there."
    }
    stopped = client.post(f"/chaos/api/runs/{run.json()['id']}/stop", json={})
    assert stopped.json()["status"] == "stopped"
    assert client.get("/api/labs").json()["running"] is None
    started = client.post("/dr/api/runs", json={"scenario_id": "steady", "armed": True})
    assert started.status_code == 202


def test_the_shell_starts_and_stops_every_lab(tmp_path, fake_tumult):
    write_run(tmp_path / "dr", "a" * 32, "running")
    app, engines = make_shell(tmp_path, fake_tumult)
    with TestClient(
        app, base_url="http://localhost:8088", raise_server_exceptions=False
    ) as client:
        assert client.get("/chaos/api/status").status_code == 200
        # The DR lab started: it marked the run a restart cut short.
        run = client.get("/dr/api/runs/" + "a" * 32)
        assert run.status_code == 200
        assert run.json()["status"] == "interrupted"
        hang = client.post(
            "/chaos/api/runs", json={"scenario_id": "hang", "armed": True}
        ).json()
    # The chaos lab stopped: it ended the run it had.
    saved = json.loads((tmp_path / "chaos" / hang["id"] / "run.json").read_text())
    assert saved["status"] == "stopped"
    assert engines["chaos"].active_run_id is None


def test_the_shell_answers_a_browser_on_this_machine_only(shell):
    app, _ = shell
    with TestClient(app, base_url="http://lab.example") as client:
        for path in ("/", "/api/labs", "/chaos/"):
            refused = client.get(path)
            assert refused.status_code == 400
            assert refused.json() == {"detail": "Use localhost to access this lab."}


def test_the_shell_sends_the_security_headers_and_an_open_health_check(labs):
    client, _ = labs
    home = client.get("/")
    assert home.headers["content-security-policy"].startswith("default-src 'self'")
    assert home.headers["x-content-type-options"] == "nosniff"
    health = client.get("/api/health")
    assert health.json() == {"status": "ok"}
    assert "set-cookie" not in health.headers


@pytest.mark.parametrize(
    "paths",
    [["api"], ["kit"], ["Chaos"], [""], ["chaos/dr"], ["-chaos"], ["chaos", "chaos"]],
)
def test_a_lab_path_is_a_free_lowercase_name(paths):
    labs = [Lab(path, "Lab", "A lab.", lambda _slot: FastAPI()) for path in paths]
    with pytest.raises(ValueError, match="lab path"):
        create_shell(labs)
