"""Lesson routes: each lesson with its progress, and the answers to a lesson with no run.

The routes read the lab engine on `app.state.engine`. It has `book`, a
`LessonBook` (labkit.progress), `list_runs()` and `kronika`, as a lab on
`RunLifecycle` has. With Krönika in the stack, a page a read lesson asks the
learner to read links to Krönika.
"""

from typing import Annotated, Any

from fastapi import FastAPI, HTTPException
from pydantic import Field, StrictInt, StringConstraints

from labkit.access import Payload
from labkit.manifest import Lesson
from labkit.progress import LessonLocked

QuestionId = Annotated[str, StringConstraints(pattern=r"^[a-z0-9-]{1,80}$")]


class AnswersRequest(Payload):
    answers: dict[QuestionId, StrictInt] = Field(max_length=20)


def lesson_view(
    lesson: Lesson, progress: dict[str, Any], kronika_url: str | None
) -> dict[str, Any]:
    """A lesson as the browser gets it: its progress, and no answers."""
    view: dict[str, Any] = {
        "id": lesson.id,
        "order": lesson.order,
        "kind": lesson.kind,
        "title": lesson.title,
        "description": lesson.description,
        "teaches": lesson.teaches,
        "requires": lesson.requires,
        "state": progress["state"],
        "locked": progress["locked"],
    }
    if lesson.kind == "run":
        view["phases"] = [phase.model_dump() for phase in lesson.phases]
        view["parameters"] = {
            name: parameter.model_dump()
            for name, parameter in lesson.parameters.items()
        }
        view["timeout_s"] = lesson.timeout_s
        return view
    view["reading"] = [
        {
            "title": item.title,
            "summary": item.summary,
            "page": item.kronika,
            "url": kronika_url + item.kronika if kronika_url and item.kronika else None,
        }
        for item in lesson.reading
    ]
    view["questions"] = [
        {"id": question.id, "prompt": question.prompt, "choices": question.choices}
        for question in lesson.questions
    ]
    return view


def add_lesson_routes(app: FastAPI) -> None:
    """Add `GET /api/lessons` and `POST /api/lessons/<id>/answers`."""

    @app.get("/api/lessons")
    async def lessons():
        engine = app.state.engine
        progress = engine.book.progress(await engine.list_runs())
        kronika_url = engine.kronika.public_url if engine.kronika else None
        return {
            "lab": engine.book.manifest.lab,
            "lessons": [
                lesson_view(lesson, progress[lesson.id], kronika_url)
                for lesson in engine.book.manifest.lessons
            ],
        }

    @app.post("/api/lessons/{lesson_id}/answers")
    async def answer(lesson_id: str, body: AnswersRequest):
        engine = app.state.engine
        if lesson_id not in {lesson.id for lesson in engine.book.manifest.lessons}:
            raise HTTPException(404, "Lesson not found.")
        try:
            return engine.book.answer(lesson_id, body.answers, await engine.list_runs())
        except LessonLocked as locked:
            raise HTTPException(409, str(locked)) from None
        except ValueError as wrong:
            raise HTTPException(400, str(wrong)) from None
