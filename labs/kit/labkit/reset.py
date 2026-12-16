"""Soft reset: the Reset button of a lab page sets the targets of the lab back.

The labs shell answers `GET <lab>/api/reset` with what Reset does for the
lab, and `POST <lab>/api/reset` makes the reset calls the lab table names
for the lab (labkit.table), in order. Each call goes to a target of the lab,
under the address in a setting of the shell, such as LAB_TARGET_URL, with
the `body` of the call as JSON, and waits `timeout_s` for the answer. A
target that refuses the connection is starting again (the shop does after
each build call), so the call tries again until `timeout_s` is over. A call
with `auth: control` carries the control token of the lab. A call with
`method: GET` is a check, such as the health of the app of the lab after
its targets were reset: it sends no body, asks again while the app answers
503, and fails the reset when the app still does not work at the end of
`timeout_s`. No call runs while a lab of the shell runs an experiment, and
a redirect is never followed, so the token goes to the target alone.

A hard reset removes the services and the volumes of the lab and starts them
again: `make lab-reset LAB=<id>` in the clone of Tumult. Each answer names it
as the next step when a soft reset is not enough.
"""

import asyncio
import json
import os
import time
from collections.abc import Mapping
from dataclasses import dataclass
from urllib.error import HTTPError, URLError
from urllib.request import Request

from fastapi import FastAPI, HTTPException

from labkit.kronika import OPENER
from labkit.runs import LabBusy, RunSlot, control_token
from labkit.table import ResetCall

# How long a call waits before it tries a target that refused it once more.
RETRY_S = 0.5


class ResetFailed(RuntimeError):
    """A reset call did not go through: the message says which and why."""


@dataclass(frozen=True)
class SoftReset:
    """The reset calls of the lab `lab`, the id of its row in the lab table."""

    lab: str
    calls: tuple[ResetCall, ...]

    @property
    def hard(self) -> str:
        """The command of the hard reset of the lab."""
        return f"make lab-reset LAB={self.lab}"

    @property
    def help(self) -> str:
        if self.calls:
            return (
                "Reset sets the target of the lab back to its start. To start "
                f"the lab again from new, run {self.hard} in the clone of Tumult."
            )
        return (
            "Each lesson rolls its fault back, so there is nothing to reset here. "
            f"To start the targets of the lab again, run {self.hard} in the "
            "clone of Tumult."
        )

    def plan(self) -> dict:
        return {
            "lab": self.lab,
            "calls": len(self.calls),
            "hard": self.hard,
            "help": self.help,
        }


def _send(call: ResetCall, base: str) -> None:
    """Send one reset call to `base`, again while the target refuses the
    connection, until the timeout of the call is over. A check (GET) asks
    again while the app answers 503: it works again once it answers 200."""
    check = call.method == "GET"
    body = None if check else json.dumps(call.body).encode()
    request = Request(base + call.path, data=body, method=call.method)
    if body is not None:
        request.add_header("Content-Type", "application/json")
    if call.auth == "control":
        try:
            request.add_header("Authorization", "Bearer " + control_token())
        except RuntimeError as error:
            raise ResetFailed(str(error)) from None
    deadline = time.monotonic() + call.timeout_s
    while True:
        try:
            with OPENER.open(request, timeout=call.timeout_s) as answer:
                answer.read()
            return
        except HTTPError as error:
            error.close()
            if not (check and error.code == 503) or _late(deadline):
                raise
        except (URLError, OSError) as error:
            if not _refused(error) or _late(deadline):
                raise
        time.sleep(RETRY_S)


def _late(deadline: float) -> bool:
    """True when one more try would end after `deadline`."""
    return time.monotonic() + RETRY_S > deadline


def _refused(error: OSError) -> bool:
    """True when the target refused the connection: its port is not open yet."""
    return isinstance(getattr(error, "reason", error), ConnectionRefusedError)


def call_target(call: ResetCall, environ: Mapping[str, str]) -> None:
    """Make one reset call; ResetFailed says why it did not go through."""
    base = environ.get(call.base, "").strip().rstrip("/")
    if not base:
        raise ResetFailed(f"The labs shell has no setting {call.base}.")
    try:
        _send(call, base)
    except HTTPError as error:
        if call.method == "GET":
            raise ResetFailed(
                f"{call.service} still does not work after the reset "
                f"({call.path} answered HTTP {error.code})."
            ) from None
        raise ResetFailed(
            f"{call.service} answered the reset with HTTP {error.code}."
        ) from None
    except (URLError, OSError) as error:
        reason = getattr(error, "reason", error)
        raise ResetFailed(
            f"{call.service} did not answer at {base} ({reason})."
        ) from None


def soft_reset(reset: SoftReset, environ: Mapping[str, str]) -> dict:
    """Make every call of `reset` in order, and say what was reset."""
    for call in reset.calls:
        call_target(call, environ)
    # A check (GET) resets nothing, so it is named in no message.
    services = [call.service for call in reset.calls if call.method != "GET"]
    # A target that takes more than one call is named once.
    named = ", ".join(dict.fromkeys(services))
    message = f"Reset done: {named} took the reset." if services else reset.help
    return {"lab": reset.lab, "reset": services, "message": message}


def _busy(slot: RunSlot) -> str:
    """Why a reset does not start: another reset, or a run of a lab."""
    if slot.resetting:
        return slot.busy()
    return (
        f"The {slot.holder} is running an experiment. Wait until it ends, then "
        "reset the lab."
    )


def add_reset_routes(
    app: FastAPI, prefix: str, reset: SoftReset, slot: RunSlot, title: str
) -> None:
    """Answer `<prefix>/api/reset`: what Reset does, and the reset itself.

    The shell adds these routes before it mounts the lab at `prefix`, so they
    answer first. The access guard of the shell already refused a request
    from another host or site. A reset holds the run slot of the shell under
    `title`, the title of the lab, so no lesson and no other reset starts
    while it runs.
    """

    @app.get(f"{prefix}/api/reset")
    async def reset_plan():
        return reset.plan()

    @app.post(f"{prefix}/api/reset")
    async def reset_lab():
        try:
            slot.take_for_reset(title)
        except LabBusy:
            raise HTTPException(409, _busy(slot)) from None
        try:
            return await asyncio.to_thread(soft_reset, reset, os.environ)
        except ResetFailed as failed:
            raise HTTPException(
                502,
                f"{failed} To start the lab again, run {reset.hard} in the clone "
                "of Tumult.",
            ) from None
        finally:
            slot.release()
