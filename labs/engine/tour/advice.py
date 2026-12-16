"""The test advice of the SLOs of a lesson, read from Krönika before a run.

The page of an SLO in Krönika (`GET /api/slos/<id>`) gives its test advice:
the band of its error budget (room, care, protect or freeze) and the reason
in plain words. The Tour asks for it with the token of the labs and turns
each band into the decision a learner takes from it.

Each answer says what to do when there is no advice: start the stack, run
the seed again, or wait for the budget to have events.
"""

import json
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request

from labkit.kronika import OPENER, TIMEOUT_S, Kronika, Unavailable

# What a learner does with each band of the test advice.
DECISIONS = {
    "room": "Test it now: chaos on this SLI is affordable.",
    "care": "Test it now, with care: a small fault, off peak.",
    "protect": "Leave it alone now: run only safe tests until its budget recovers.",
    "freeze": "Do not test it: inject no fault until its budget recovers.",
}
NO_ADVICE = "No advice yet."
NO_KRONIKA = (
    "This stack has no Krönika, so the Tour cannot read the test advice. "
    "Start the demo stack with make demo."
)
RESTART = "Run make demo again: the service lab-setup makes a new token."


class NoAdvice(RuntimeError):
    """Krönika gave no advice for any SLO: the message says why."""


def _page(kronika: Kronika, slo_id: str) -> dict[str, Any] | None:
    """The page of the SLO `slo_id`, or None when Krönika does not keep it.

    Raises NoAdvice when Krönika cannot be asked, does not answer or
    refuses.
    """
    try:
        token = kronika.token()
    except Unavailable as error:
        raise NoAdvice(f"The Tour cannot ask Krönika: {error}. {RESTART}") from None
    request = Request(f"{kronika.url}/api/slos/{quote(slo_id, safe='')}")
    request.add_unredirected_header("Authorization", "Bearer " + token)
    try:
        # The address is the daemon of the stack, set by the compose file.
        with OPENER.open(request, timeout=TIMEOUT_S) as response:  # nosec B310
            body = response.read()
    except HTTPError as error:
        _unless_missing(error.code)
        return None
    except (URLError, OSError) as error:
        reason = getattr(error, "reason", error)
        raise NoAdvice(
            f"Krönika did not answer at {kronika.url} ({reason}). Start the demo "
            "stack with make demo."
        ) from error
    try:
        page = json.loads(body or b"{}")
    except ValueError:
        raise NoAdvice(
            "Krönika gave an answer that is not JSON when the Tour asked for the SLO."
        ) from None
    return page if isinstance(page, dict) else {}


def _unless_missing(status: int) -> None:
    """Nothing for an SLO Krönika does not keep (404); NoAdvice for any
    other status."""
    if status in {401, 403}:
        raise NoAdvice(
            f"Krönika refused the token of the labs (HTTP {status}). {RESTART}"
        )
    if status != 404:
        raise NoAdvice(
            f"Krönika answered HTTP {status} when the Tour asked for the SLO."
        )


def _advice(kronika: Kronika, slo_id: str) -> dict[str, Any]:
    """The advice of one SLO for the page of the Tour."""
    page = _page(kronika, slo_id)
    url = f"{kronika.public_url}/slos/{quote(slo_id, safe='')}"
    if page is None:
        reason = (
            f"Krönika has no SLO {slo_id}. The seed of make demo saves it: run "
            "make demo again."
        )
        return _line(slo_id, slo_id, None, reason, url)
    slo = page.get("slo") or {}
    given = slo.get("test_advice") or {}
    return _line(
        slo_id, slo.get("name") or slo_id, given.get("band"), given.get("reason"), url
    )


def _line(
    slo_id: str, name: str, band: str | None, reason: str | None, url: str
) -> dict[str, Any]:
    """One SLO with its band, the reason and what a learner does with it."""
    return {
        "id": slo_id,
        "name": name,
        "band": band,
        "reason": reason,
        "decision": DECISIONS.get(band or "", NO_ADVICE),
        "url": url,
    }


def read_advice(kronika: Kronika | None, slo_ids: tuple[str, ...]) -> dict[str, Any]:
    """The advice of each SLO of `slo_ids`, in order, or why there is none."""
    if not slo_ids:
        return {"advice": [], "reason": None}
    if kronika is None:
        return {"advice": [], "reason": NO_KRONIKA}
    try:
        return {
            "advice": [_advice(kronika, slo_id) for slo_id in slo_ids],
            "reason": None,
        }
    except NoAdvice as error:
        return {"advice": [], "reason": str(error)}
