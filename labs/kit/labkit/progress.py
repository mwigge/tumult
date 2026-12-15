"""Lesson progress: what the learner has done, and what a locked lesson needs first.

Progress belongs to the lab and lives on its data volume, so it outlasts a
reload and a restart. A run lesson is done once one of its runs completed:
Tumult ran, and the run passed the checks of the lesson. It is tried while it
has runs and none completed. A read lesson is done once the learner answered
each of its questions right. A lesson whose prerequisites (`requires`) are not
all done is locked: it names the lessons to finish first, and the lab neither
starts its run nor takes its answers.
"""

import json
import logging
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

from labkit.manifest import Lesson, Manifest
from labkit.runs import atomic_json, now

LOGGER = logging.getLogger(__name__)
ANSWERS_NAME = "answers.json"
# What a wrong answer gets in place of the reason a right one gets.
NOT_YET = "Look again at what you read, then choose again."
Runs = Sequence[Mapping[str, Any]]


class LessonLocked(RuntimeError):
    """A lesson the learner cannot do yet. The message names what to finish first."""


def first_finish(titles: Sequence[str]) -> str:
    """The sentence a locked lesson shows, such as `Finish the lesson "A" first.`"""
    quoted = [f'"{title}"' for title in titles]
    if len(quoted) == 1:
        return f"Finish the lesson {quoted[0]} first."
    return f"Finish the lessons {', '.join(quoted[:-1])} and {quoted[-1]} first."


class LessonBook[L: Lesson]:
    """The lessons of a lab with the progress of each.

    The runs of a lesson come from the run records of the lab (`list_runs()`
    of `RunLifecycle`). The right answers of a read lesson are kept in
    `answers.json` in the data folder of the lab. A lab with its own lesson
    fields gets its own lessons back from `open_lesson`.
    """

    def __init__(self, manifest: Manifest[L], data_dir: Path) -> None:
        self.manifest = manifest
        self.path = Path(data_dir) / ANSWERS_NAME
        self._answered = self._load()

    def _load(self) -> dict[str, str]:
        """The read lessons answered right, with the time; empty when none."""
        try:
            saved = json.loads(self.path.read_text(encoding="utf-8"))
        except FileNotFoundError:
            return {}
        except (OSError, ValueError) as error:
            LOGGER.warning("Lesson answers the lab cannot use: %s", error)
            return {}
        read = {lesson.id for lesson in self.manifest.lessons if lesson.kind == "read"}
        if not isinstance(saved, dict) or any(
            lesson_id not in read or not isinstance(at, str)
            for lesson_id, at in saved.items()
        ):
            LOGGER.warning(
                "Lesson answers the lab cannot use: %s holds no answers of "
                "these lessons",
                self.path.name,
            )
            return {}
        return saved

    def _own_state(self, lesson: Lesson, runs: Runs) -> str:
        """done, tried or new, before its prerequisites count."""
        if lesson.kind == "read":
            return "done" if lesson.id in self._answered else "new"
        statuses = [
            run.get("status") for run in runs if run.get("scenario_id") == lesson.id
        ]
        if "completed" in statuses:
            return "done"
        return "tried" if statuses else "new"

    def progress(self, runs: Runs) -> dict[str, dict[str, Any]]:
        """Each lesson by id: its state, the lessons it still needs, and why it is locked.

        The state is done, tried, new or locked. `needs` lists the id and
        title of each prerequisite not done yet; `locked` is the sentence that
        names them, or None.
        """
        states = {
            lesson.id: self._own_state(lesson, runs) for lesson in self.manifest.lessons
        }
        result: dict[str, dict[str, Any]] = {}
        for lesson in self.manifest.lessons:
            needs = [
                self.manifest.lesson(need)
                for need in lesson.requires
                if states[need] != "done"
            ]
            result[lesson.id] = {
                "state": "locked" if needs else states[lesson.id],
                "needs": [{"id": need.id, "title": need.title} for need in needs],
                "locked": (
                    first_finish([need.title for need in needs]) if needs else None
                ),
            }
        return result

    def open_lesson(self, lesson_id: str, runs: Runs) -> L:
        """The lesson, once its prerequisites are done.

        Raises ValueError for an unknown lesson, and LessonLocked with the
        sentence of what to finish first for a locked one.
        """
        lesson = self.manifest.lesson(lesson_id)
        locked = self.progress(runs)[lesson.id]["locked"]
        if locked:
            raise LessonLocked(locked)
        return lesson

    def answer(
        self, lesson_id: str, chosen: Mapping[str, int], runs: Runs
    ) -> dict[str, Any]:
        """Judge the answers to a read lesson, and keep the lesson done once all are right.

        `chosen` gives, for each question id, the place of the chosen answer
        in its choices, from 0. Raises ValueError for answers that do not fit
        the lesson, and LessonLocked for a locked lesson.
        """
        lesson = self.open_lesson(lesson_id, runs)
        if lesson.kind != "read":
            raise ValueError(f"{lesson.title} is judged on its run, not on answers")
        asked = [question.id for question in lesson.questions]
        unknown = [question_id for question_id in chosen if question_id not in asked]
        if unknown:
            raise ValueError(f"{lesson.title} has no question {unknown[0]}")
        results = []
        for question in lesson.questions:
            if question.id not in chosen:
                raise ValueError(f"Answer every question: {question.id} has no answer")
            place = chosen[question.id]
            if not 0 <= place < len(question.choices):
                raise ValueError(f"Question {question.id} has no choice {place}")
            right = question.choices[place] == question.answer
            results.append(
                {
                    "id": question.id,
                    "right": right,
                    "explain": question.explain if right else NOT_YET,
                }
            )
        done = all(result["right"] for result in results)
        if done and lesson.id not in self._answered:
            self._answered[lesson.id] = now()
            self.path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
            atomic_json(self.path, self._answered)
        return {"lesson": lesson.id, "done": done, "questions": results}
