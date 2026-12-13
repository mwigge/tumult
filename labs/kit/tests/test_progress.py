"""A learner sees what each lesson needs first and how far they got, and a
lesson with no run is done once its questions are answered right."""

import json
import logging
import time

import pytest
from conftest import LAB_LESSONS, LessonLab, make_app, write_lessons
from fastapi.testclient import TestClient

from labkit.kronika import Kronika
from labkit.manifest import load_manifest
from labkit.progress import LessonBook, LessonLocked

BACKUP = 'Finish the lesson "Back up, then prove it" first.'
BOTH = 'Finish the lessons "Back up, then prove it" and "Planned switchover" first.'
RIGHT = {"counts": 1, "where": 0}


def book_at(tmp_path) -> LessonBook:
    manifest = load_manifest(write_lessons(tmp_path, LAB_LESSONS))
    return LessonBook(manifest, tmp_path / "data")


def run(lesson_id: str, status: str) -> dict:
    return {"scenario_id": lesson_id, "status": status}


DONE_BOTH = [run("backup", "completed"), run("switchover", "completed")]


def states(progress: dict) -> dict:
    return {lesson_id: item["state"] for lesson_id, item in progress.items()}


def test_a_new_lab_opens_the_first_lesson_and_locks_the_lessons_that_need_it(
    tmp_path,
):
    progress = book_at(tmp_path).progress([])
    assert states(progress) == {
        "backup": "new",
        "switchover": "locked",
        "auditor": "locked",
    }
    assert progress["backup"] == {"state": "new", "needs": [], "locked": None}
    assert progress["switchover"]["needs"] == [
        {"id": "backup", "title": "Back up, then prove it"}
    ]
    assert progress["switchover"]["locked"] == BACKUP
    assert progress["auditor"]["locked"] == BOTH


def test_a_run_lesson_is_tried_until_one_of_its_runs_completes(tmp_path):
    book = book_at(tmp_path)
    tried = book.progress([run("backup", "failed"), run("backup", "stopped")])
    assert states(tried) == {
        "backup": "tried",
        "switchover": "locked",
        "auditor": "locked",
    }
    done = book.progress([run("backup", "failed"), run("backup", "completed")])
    assert states(done) == {"backup": "done", "switchover": "new", "auditor": "locked"}
    assert done["auditor"]["locked"] == 'Finish the lesson "Planned switchover" first.'
    # A run of another lesson, or one that is still running, is not done.
    assert states(book.progress([run("switchover", "running")]))["backup"] == "new"


def test_a_locked_lesson_does_not_open_and_says_what_to_finish_first(tmp_path):
    book = book_at(tmp_path)
    assert book.open_lesson("backup", []).id == "backup"
    with pytest.raises(LessonLocked, match=BACKUP):
        book.open_lesson("switchover", [])
    with pytest.raises(LessonLocked) as locked:
        book.open_lesson("auditor", [run("backup", "completed")])
    assert str(locked.value) == 'Finish the lesson "Planned switchover" first.'
    assert book.open_lesson("auditor", DONE_BOTH).kind == "read"
    with pytest.raises(ValueError, match="Unknown lesson"):
        book.open_lesson("restore", [])


def test_a_read_lesson_is_done_once_every_answer_is_right(tmp_path):
    book = book_at(tmp_path)
    wrong = book.answer("auditor", {"counts": 0, "where": 0}, DONE_BOTH)
    assert wrong == {
        "lesson": "auditor",
        "done": False,
        "questions": [
            {
                "id": "counts",
                "right": False,
                "explain": "Look again at what you read, then choose again.",
            },
            {
                "id": "where",
                "right": True,
                "explain": "Each lab run lands in Krönika, in the environment lab.",
            },
        ],
    }
    assert book.progress(DONE_BOTH)["auditor"]["state"] == "new"
    assert not (tmp_path / "data" / "answers.json").exists()
    right = book.answer("auditor", RIGHT, DONE_BOTH)
    assert right["done"] is True
    assert [item["right"] for item in right["questions"]] == [True, True]
    assert book.progress(DONE_BOTH)["auditor"]["state"] == "done"
    # A wrong answer later keeps the lesson done.
    book.answer("auditor", {"counts": 0, "where": 1}, DONE_BOTH)
    assert book.progress(DONE_BOTH)["auditor"]["state"] == "done"


def test_a_read_lesson_stays_done_after_the_lab_restarts(tmp_path):
    book_at(tmp_path).answer("auditor", RIGHT, DONE_BOTH)
    saved = json.loads((tmp_path / "data" / "answers.json").read_text())
    assert list(saved) == ["auditor"]
    assert book_at(tmp_path).progress(DONE_BOTH)["auditor"]["state"] == "done"


@pytest.mark.parametrize(
    "lesson,answers,reason",
    [
        ("auditor", {"counts": 1}, "Answer every question: where has no answer"),
        ("auditor", {**RIGHT, "why": 0}, "Read it like an auditor has no question why"),
        ("auditor", {"counts": 2, "where": 0}, "Question counts has no choice 2"),
        ("auditor", {"counts": -1, "where": 0}, "Question counts has no choice -1"),
        ("backup", {}, "Back up, then prove it is judged on its run, not on answers"),
    ],
)
def test_answers_name_each_question_of_a_read_lesson_with_one_of_its_choices(
    tmp_path, lesson, answers, reason
):
    with pytest.raises(ValueError) as refused:
        book_at(tmp_path).answer(lesson, answers, DONE_BOTH)
    assert str(refused.value) == reason


def test_a_locked_read_lesson_takes_no_answers(tmp_path):
    book = book_at(tmp_path)
    with pytest.raises(LessonLocked, match=BOTH):
        book.answer("auditor", RIGHT, [])
    assert not (tmp_path / "data" / "answers.json").exists()


@pytest.mark.parametrize(
    "text", ["not json", "[]", '{"auditor": 1}', '{"backup": "2026-12-13"}']
)
def test_answers_the_lab_cannot_use_are_logged_and_the_lesson_starts_new(
    tmp_path, caplog, text
):
    data = tmp_path / "data"
    data.mkdir()
    (data / "answers.json").write_text(text)
    with caplog.at_level(logging.WARNING, logger="labkit.progress"):
        progress = book_at(tmp_path).progress(DONE_BOTH)
    assert progress["auditor"]["state"] == "new"
    assert "Lesson answers the lab cannot use" in caplog.text


@pytest.fixture
def lab(tmp_path, fake_tumult):
    path = write_lessons(tmp_path, LAB_LESSONS)
    return LessonLab(tmp_path / "data", fake_tumult, path)


@pytest.fixture
def client(tmp_path, lab):
    with TestClient(
        make_app(lab, tmp_path / "web"), base_url="http://localhost:8091"
    ) as client:
        # A browser opens the page, and so its session, before it posts.
        client.get("/api/lessons")
        yield client


def test_the_lessons_route_gives_the_lab_and_each_lesson_with_its_progress(client):
    lessons = client.get("/api/lessons").json()
    assert lessons["lab"] == "demo"
    backup, switchover, auditor = lessons["lessons"]
    assert backup == {
        "id": "backup",
        "order": 1,
        "kind": "run",
        "title": "Back up, then prove it",
        "description": "Back up the orders, then restore them into a copy.",
        "teaches": "A backup is proven only by a restore.",
        "requires": [],
        "state": "new",
        "locked": None,
        "phases": [{"id": "run", "title": "Run"}],
        "parameters": {},
        "timeout_s": 45,
    }
    assert (switchover["state"], switchover["locked"]) == ("locked", BACKUP)
    assert switchover["requires"] == ["backup"]
    assert auditor["kind"] == "read"
    assert (auditor["state"], auditor["locked"]) == ("locked", BOTH)
    # Without Krönika a page of Krönika has no link; the page says why.
    assert auditor["reading"] == [
        {
            "title": "DR register",
            "summary": "Every DR run and record, by target.",
            "page": "/dr",
            "url": None,
        },
        {
            "title": "Run sheet",
            "summary": "The plan of the day and its roles.",
            "page": None,
            "url": None,
        },
    ]
    # The questions go to the browser without their answers.
    assert auditor["questions"] == [
        {
            "id": "counts",
            "prompt": "Which run counts for the restore row?",
            "choices": ["Any run of the day", "A run with a restore step"],
        },
        {
            "id": "where",
            "prompt": "Where does an auditor find your run?",
            "choices": ["In Krönika", "In the lab only"],
        },
    ]
    assert "timeout_s" not in auditor and "phases" not in auditor


def test_a_page_to_read_links_to_the_krönika_of_the_stack(tmp_path, fake_tumult):
    path = write_lessons(tmp_path, LAB_LESSONS)
    kronika = Kronika(
        url="http://tumultd:4318",
        token_file=tmp_path / "token",
        public_url="http://localhost:14318",
    )
    lab = LessonLab(tmp_path / "data", fake_tumult, path, kronika=kronika)
    with TestClient(
        make_app(lab, tmp_path / "web"), base_url="http://localhost:8088"
    ) as client:
        auditor = client.get("/api/lessons").json()["lessons"][2]
    assert [item["url"] for item in auditor["reading"]] == [
        "http://localhost:14318/dr",
        None,
    ]


def finish(client: TestClient, lesson_id: str) -> None:
    """Run the lesson through the run routes and wait until the run ends."""
    started = client.post("/api/runs", json={"scenario_id": lesson_id, "armed": True})
    assert started.status_code == 202
    for _ in range(500):
        if client.get(f"/api/runs/{started.json()['id']}").json()["finished_at"]:
            return
        time.sleep(0.02)
    pytest.fail("The run never finished")


def test_a_locked_lesson_does_not_start_and_says_what_to_finish_first(client):
    locked = client.post("/api/runs", json={"scenario_id": "switchover", "armed": True})
    assert locked.status_code == 409
    assert locked.json() == {"detail": BACKUP}
    assert client.get("/api/runs").json() == []
    finish(client, "backup")
    lessons = client.get("/api/lessons").json()["lessons"]
    assert [lesson["state"] for lesson in lessons] == ["done", "new", "locked"]
    finish(client, "switchover")


def test_a_read_lesson_has_no_run(client):
    for lesson in ("backup", "switchover"):
        finish(client, lesson)
    refused = client.post("/api/runs", json={"scenario_id": "auditor", "armed": True})
    assert refused.status_code == 400


def test_the_answers_route_judges_a_read_lesson_once_it_is_open(client):
    answers = "/api/lessons/auditor/answers"
    locked = client.post(answers, json={"answers": RIGHT})
    assert (locked.status_code, locked.json()) == (409, {"detail": BOTH})
    for lesson in ("backup", "switchover"):
        finish(client, lesson)
    wrong = client.post(answers, json={"answers": {"counts": 0, "where": 0}})
    assert wrong.status_code == 200
    assert wrong.json()["done"] is False
    right = client.post(answers, json={"answers": RIGHT})
    assert right.json()["done"] is True
    assert client.get("/api/lessons").json()["lessons"][2]["state"] == "done"


@pytest.mark.parametrize(
    "path,body,status,detail",
    [
        (
            "/api/lessons/restore/answers",
            {"answers": RIGHT},
            404,
            "Lesson not found.",
        ),
        (
            "/api/lessons/backup/answers",
            {"answers": {"counts": 0}},
            400,
            "Back up, then prove it is judged on its run, not on answers",
        ),
        (
            "/api/lessons/auditor/answers",
            {"answers": {"counts": "1"}},
            422,
            "Invalid request. Check the fields and try again.",
        ),
        (
            "/api/lessons/auditor/answers",
            {"answers": RIGHT, "score": 10},
            422,
            "Invalid request. Check the fields and try again.",
        ),
    ],
)
def test_the_answers_route_refuses_what_it_cannot_judge(
    client, path, body, status, detail
):
    refused = client.post(path, json=body)
    assert (refused.status_code, refused.json()) == (status, {"detail": detail})
