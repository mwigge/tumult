"""What the tests of the chaos lab share: `tumult slo check` as the lab runs
it once a run ended.

The tests that act out a run replace `asyncio.create_subprocess_exec`, so
the check of the SLO comes to their stand-in too. `slo_aware` answers it
with what the real `tumult slo check` printed on the recorded journal of the
latency lesson (tests/journals/latency-estimate.slo-check.txt), and hands
every other call to the stand-in of the test.
"""

from collections.abc import Awaitable, Callable
from pathlib import Path
from types import SimpleNamespace
from typing import Any
from unittest.mock import AsyncMock

JOURNALS = Path(__file__).with_name("journals")
SLO_OUTPUT = (JOURNALS / "latency-estimate.slo-check.txt").read_text()
# The exit code of `tumult slo check` for a run that missed the target.
MISSED = 1


SLO_CHECKS: list[tuple[Any, ...]] = []
# The calls of `tumult tools allow-host` a run made, each with its options.
ALLOWED: list[tuple[tuple[Any, ...], dict[str, Any]]] = []


def slo_aware(
    launch: Callable[..., Awaitable[Any]],
) -> Callable[..., Awaitable[Any]]:
    """`launch`, with the check of the SLO and the allow-host of a target
    answered as the real commands do. The arguments of each check go to
    `SLO_CHECKS`, and of each allow-host to `ALLOWED`."""
    SLO_CHECKS.clear()
    ALLOWED.clear()

    async def either(*args: Any, **kwargs: Any) -> Any:
        if args[1:3] == ("tools", "allow-host"):
            ALLOWED.append((args, kwargs))
            return SimpleNamespace(
                returncode=0,
                communicate=AsyncMock(return_value=(b"", b"")),
                kill=lambda: None,
                wait=AsyncMock(return_value=0),
            )
        if args[1:3] == ("slo", "check"):
            SLO_CHECKS.append(args)
            return SimpleNamespace(
                returncode=MISSED,
                communicate=AsyncMock(return_value=(SLO_OUTPUT.encode(), b"")),
                kill=lambda: None,
                wait=AsyncMock(return_value=MISSED),
            )
        return await launch(*args, **kwargs)

    return either
