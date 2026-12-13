"""Hooks: calls to the control API of a lab target before and after a run.

A lesson names its hooks in `before` and `after`, such as a switch of the
build of the shop or a new standby for the DR pair. A hook is a POST of a
JSON body to a path of a target, with the control token of the lab in
`Authorization: Bearer <token>`, as the control APIs of the lab targets take
it. The lab gives each target it may call as a `Target`; a manifest that
names another target does not load.

`RunLifecycle._call_hooks` calls the hooks of a run and keeps each answer as
an event of the run.
"""

import json
from dataclasses import dataclass, field
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request

from labkit.kronika import OPENER
from labkit.manifest import Hook


@dataclass(frozen=True)
class Target:
    """A lab target with a control API: its address in the stack and its token."""

    url: str
    token: str = field(repr=False)

    def __post_init__(self) -> None:
        if urlsplit(self.url).scheme not in {"http", "https"}:
            raise ValueError(
                f"A target address must be http, such as http://shop:8080, "
                f"not {self.url!r}"
            )


class HookError(RuntimeError):
    """A hook failed. The message names the target, the call and the answer."""


def call_hook(target: Target, hook: Hook) -> int:
    """Send `hook` to `target` and give its HTTP status.

    Raises HookError when the target answers anything but 2xx (a redirect
    too: the token goes to the target only) or does not answer.
    """
    request = Request(
        target.url.rstrip("/") + hook.call,
        data=json.dumps(hook.body).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    request.add_unredirected_header("Authorization", "Bearer " + target.token)
    try:
        # The address is a lab target of the stack, set by the lab.
        with OPENER.open(request, timeout=hook.timeout_s) as response:  # nosec B310
            return int(response.status)
    except HTTPError as error:
        raise HookError(
            f"{hook.target} answered {hook.call} with HTTP {error.code}"
        ) from error
    except (URLError, OSError) as error:
        reason = getattr(error, "reason", error)
        raise HookError(
            f"{hook.target} did not answer {hook.call} ({reason})"
        ) from error
