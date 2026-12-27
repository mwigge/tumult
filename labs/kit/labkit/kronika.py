"""Krönika, the web UI of Tumult, as the place where the runs of a lab land.

In the demo stack every lab run goes to Krönika. `tumult run` sends its
journal to the daemon itself (`TUMULT_DAEMON_URL` in the environment of the
run, with the token of the user lab-runner that the service lab-setup
wrote), and the traces of the run go to the collector. After the run the
lab asks Krönika for the run, so the lesson page says "Saved in Krönika"
with a link, or why not.

A lab with no `LAB_DAEMON_URL`, such as the standalone chaos lab, keeps its
runs to itself: they run with `--no-ingest`.

`tumult gameday run` sends each run of a GameDay, then the GameDay itself as
a campaign. The lab asks Krönika for each run and for the campaign, so the
lesson page links to each run and to the GameDay.

A lab may also read the test advice of an SLO as its page in Krönika shows
it (`slo_advice`), to say whether a test fits the error budget now.

The shell asks Krönika whether its people sign in with the known password of
a new demo (`known_password`), so a page shows that password only while it
works.

The settings come from the environment of the lab. They are the lab's own,
so a `TUMULT_DAEMON_URL` of the shell of a developer does not send runs:

    LAB_DAEMON_URL         the daemon, as the lab reaches it
    LAB_DAEMON_TOKEN_FILE  the file that holds the token of lab-runner
    LAB_KRONIKA_URL        Krönika, as the browser of the learner reaches it
    LAB_OTLP_ENDPOINT      the collector, for the traces of the runs
"""

import json
import os
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any, NamedTuple
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlsplit
from urllib.request import (
    HTTPRedirectHandler,
    ProxyHandler,
    Request,
    build_opener,
)

from labkit import journal_reader
from labkit.slo import BANDS

TOKEN_PREFIX = "kro_"
TIMEOUT_S = 5
LOG_TAIL_BYTES = 65536
NOT_STORED = "the run was not stored: "
GAMEDAY_NOT_STORED = "the GameDay was not stored: "
# The key of the journal of a GameDay that holds its id: the id of its
# campaign in Krönika.
GAMEDAY_ID = "gameday_id"
JOURNAL_AT = " Its journal is at "
SAVED = "Saved in Krönika."
RESTART = "Run make demo again: the service lab-setup makes a new token."
# The password of every person of a new demo: the default of DEMO_PASSWORD.
DEMO_PASSWORD = "admin"  # nosec B105


class _NoRedirect(HTTPRedirectHandler):
    """Answer a redirect as it is: the token goes to the daemon only."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


OPENER = build_opener(ProxyHandler({}), _NoRedirect())


class Unavailable(RuntimeError):
    """The lab cannot send its runs to Krönika: the message says why."""


@dataclass(frozen=True)
class Kronika:
    """Where the runs of a lab go, and where the learner opens them."""

    url: str
    token_file: Path
    public_url: str
    otlp_endpoint: str | None = None

    @classmethod
    def from_env(cls, environ: Mapping[str, str] | None = None) -> "Kronika | None":
        """The Krönika of the stack, or None for a lab alone.

        Raises ValueError for a daemon the lab cannot use, so a lab with a
        wrong setting does not start.
        """
        values = os.environ if environ is None else environ
        url = values.get("LAB_DAEMON_URL", "").strip().rstrip("/")
        if not url:
            return None
        if urlsplit(url).scheme not in {"http", "https"}:
            raise ValueError(
                f"LAB_DAEMON_URL must be an http address, such as "
                f"http://tumultd:4318, not {url!r}"
            )
        token_file = values.get("LAB_DAEMON_TOKEN_FILE", "").strip()
        if not token_file:
            raise ValueError(
                "LAB_DAEMON_URL is set, so LAB_DAEMON_TOKEN_FILE must name "
                "the file with the token of lab-runner"
            )
        public_url = values.get("LAB_KRONIKA_URL", "").strip().rstrip("/") or url
        otlp = values.get("LAB_OTLP_ENDPOINT", "").strip() or None
        return cls(url, Path(token_file), public_url, otlp)

    def token(self) -> str:
        """The token of lab-runner; Unavailable with the reason when there is none."""
        try:
            token = self.token_file.read_text(encoding="utf-8").strip()
        except FileNotFoundError:
            raise Unavailable(f"there is no token file {self.token_file}") from None
        except (OSError, UnicodeError) as error:
            raise Unavailable(
                f"the token file {self.token_file} cannot be read: {error}"
            ) from error
        if not token.startswith(TOKEN_PREFIX):
            raise Unavailable(f"the token file {self.token_file} holds no token")
        return token


class Sending(NamedTuple):
    """How a run reaches Krönika.

    `arguments` go after the journal path of `tumult run`, `environment`
    goes into the environment of the run, and `refusal` says why a run of
    a lab in the stack is not sent.
    """

    arguments: list[str]
    environment: dict[str, str]
    refusal: str | None


def sending(kronika: Kronika | None) -> Sending:
    """How the next run reaches `kronika`; `--no-ingest` when it cannot."""
    if kronika is None:
        return Sending(["--no-ingest"], {}, None)
    try:
        token = kronika.token()
    except Unavailable as error:
        return Sending(["--no-ingest"], {}, str(error))
    environment = {"TUMULT_DAEMON_URL": kronika.url, "TUMULT_DAEMON_TOKEN": token}
    if kronika.otlp_endpoint:
        environment["OTEL_EXPORTER_OTLP_ENDPOINT"] = kronika.otlp_endpoint
        environment["TUMULT_OTEL_ENABLED"] = "true"
    return Sending([], environment, None)


def _not_saved(reason: str) -> dict:
    return {"saved": False, "reason": reason}


def _document(journal: Path | None) -> dict[str, Any]:
    """The journal at `journal` as dicts and lists; {} when there is none or
    it cannot be read."""
    if journal is None:
        return {}
    try:
        document = journal_reader.read_toon(journal.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError):
        return {}
    return document if isinstance(document, dict) else {}


def _an_id(value: object) -> str | None:
    return value if isinstance(value, str) and value.strip() else None


def _run_ids(document: dict[str, Any]) -> list[str]:
    """The ids of the runs a journal holds: its own run, or each run of the
    journal of a GameDay, in order."""
    if GAMEDAY_ID not in document:
        run_id = _an_id(document.get("experiment_id"))
        return [run_id] if run_id else []
    runs = document.get("experiment_journals")
    found = [
        _an_id(run.get("experiment_id"))
        for run in (runs if isinstance(runs, list) else [])
        if isinstance(run, dict)
    ]
    return [run_id for run_id in found if run_id]


def _why_not_stored(log: Path, prefix: str = NOT_STORED) -> str | None:
    """What Tumult said when it did not store the run, or the GameDay with
    the prefix GAMEDAY_NOT_STORED, from its log."""
    try:
        with log.open("rb") as handle:
            handle.seek(max(0, log.stat().st_size - LOG_TAIL_BYTES))
            tail = handle.read().decode("utf-8", errors="replace")
    except OSError:
        return None
    lines = [line for line in tail.splitlines() if line.startswith(prefix)]
    if not lines:
        return None
    return lines[-1].removeprefix(prefix).split(JOURNAL_AT, 1)[0]


def _get(kronika: Kronika, path: str) -> tuple[int, Any]:
    """The HTTP status of the daemon for `path`, and its JSON answer: {}
    when the answer is no JSON."""
    request = Request(kronika.url + path)
    request.add_unredirected_header("Authorization", "Bearer " + kronika.token())
    try:
        # The address is the daemon of the stack, set by the compose file.
        with OPENER.open(request, timeout=TIMEOUT_S) as response:  # nosec B310
            status, body = int(response.status), response.read()
    except HTTPError as error:
        return error.code, {}
    try:
        return status, json.loads(body or b"{}")
    except ValueError:
        return status, {}


def _asked(kronika: Kronika, path: str) -> tuple[int, Any] | dict:
    """The answer of the daemon for `path`, or the run record when the lab
    could not ask: why it is not saved."""
    try:
        return _get(kronika, path)
    except Unavailable as error:
        return _not_saved(f"The run was not sent to Krönika: {error}. {RESTART}")
    except (URLError, OSError) as error:
        reason = getattr(error, "reason", error)
        return _not_saved(
            f"Krönika did not answer at {kronika.url} ({reason}). Start the "
            "demo stack with make demo."
        )


def known_password(kronika: Kronika) -> str | None:
    """The password of the people of a new demo, while Krönika says that
    admin signs in with it. None for any other password, and when Krönika
    does not say: the page then names DEMO_PASSWORD of .env."""
    asked = _asked(kronika, "/api/me")
    me = asked[1] if isinstance(asked, tuple) else None
    known = isinstance(me, dict) and me.get("demo_sign_in") is True
    return DEMO_PASSWORD if known else None


def _no_advice(reason: str) -> dict[str, Any]:
    return {"band": None, "reason": reason, "read": False}


def slo_advice(kronika: Kronika | None, slo_id: str) -> dict[str, Any]:
    """The test advice of the SLO `slo_id` as its page in Krönika shows it
    now: `band` (room, care, protect or freeze, or None when the window of
    the SLO holds no event), `reason`, and `read`, True when Krönika gave
    the advice. A lab alone, or one that cannot ask, reads no band, and
    the reason says why."""
    if kronika is None:
        return _no_advice(
            "The lab runs alone, with no Krönika to read the advice from."
        )
    try:
        status, page = _get(kronika, f"/api/slos/{quote(slo_id, safe='')}")
    except Unavailable as error:
        return _no_advice(f"The lab has no token for Krönika: {error}. {RESTART}")
    except (URLError, OSError) as error:
        reason = getattr(error, "reason", error)
        return _no_advice(
            f"Krönika did not answer at {kronika.url} ({reason}). Start the demo "
            "stack with make demo."
        )
    if status != 200:
        return _no_advice(f"Krönika answered HTTP {status} for the SLO {slo_id}.")
    newest = page.get("slo") if isinstance(page, dict) else None
    advice = newest.get("test_advice") if isinstance(newest, dict) else None
    band = advice.get("band") if isinstance(advice, dict) else "no advice"
    reason = advice.get("reason") if isinstance(advice, dict) else None
    if (band is not None and band not in BANDS) or not isinstance(reason, str):
        return _no_advice(f"Krönika gave no test advice for the SLO {slo_id}.")
    return {"band": band, "reason": reason, "read": True}


def _not_held(status: int, missing: str) -> dict:
    """Why Krönika holds no run for an answer that is not 200; `missing`
    for 404."""
    if status in {401, 403}:
        return _not_saved(
            f"Krönika refused the token of the labs (HTTP {status}). {RESTART}"
        )
    if status != 404:
        return _not_saved(
            f"Krönika answered HTTP {status} when the lab asked for the run."
        )
    return _not_saved(missing)


def arrival(
    kronika: Kronika, journal: Path | None, log: Path, refusal: str | None = None
) -> dict:
    """Whether Krönika holds the run: a link to it, or the reason it does not.

    `refusal` is the reason the run was not sent, from `sending`. The run
    of a GameDay is saved when Krönika holds each of its runs and the
    GameDay (`day_arrival`).
    """
    if refusal:
        return _not_saved(
            f"The run was not sent to Krönika: {refusal}. Start the stack "
            "with make demo: the service lab-setup writes the token."
        )
    document = _document(journal)
    run_ids = _run_ids(document)
    if not run_ids:
        return _not_saved(
            "The run left no journal with a run id, so there was nothing to "
            "send to Krönika."
        )
    why = _why_not_stored(log)
    missing = (
        f"Krönika did not store the run: {why}"
        if why
        else "Krönika has no record of this run. The log of the run (tumult.log) "
        "says why."
    )
    if GAMEDAY_ID in document:
        return day_arrival(kronika, str(document[GAMEDAY_ID]), run_ids, log, missing)
    return look_up(kronika, run_ids[0], missing)


def day_arrival(
    kronika: Kronika, campaign_id: str, run_ids: list[str], log: Path, missing: str
) -> dict:
    """Whether Krönika holds the GameDay whose journal has the id
    `campaign_id`, and each of its runs `run_ids`.

    The answer has `runs`, the answer for each run, and `gameday`, the link
    to the GameDay with the state and the environment of its campaign. It is
    saved, with the link to its first run, when Krönika holds them all;
    else the reason names the first that is missing. `missing` is the
    reason for a run that Krönika does not hold.
    """
    runs = [look_up(kronika, run_id, missing) for run_id in run_ids]
    why = _why_not_stored(log, GAMEDAY_NOT_STORED)
    day = look_up_campaign(
        kronika,
        campaign_id,
        (
            f"Krönika holds the runs, and not the GameDay: {why}"
            if why
            else "Krönika holds the runs, and not the GameDay. The log of the run "
            "(tumult.log) says why."
        ),
    )
    found = {"runs": runs, "gameday": day}
    for number, run in enumerate(runs, start=1):
        if not run["saved"]:
            reason = f"Run {number} of the GameDay: {run['reason']}"
            return {**_not_saved(reason), **found}
    if not day["saved"]:
        return {**_not_saved(day["reason"]), **found}
    message = f"Saved in Krönika: the GameDay and its {len(runs)} runs."
    return {"saved": True, "url": runs[0]["url"], "message": message, **found}


def look_up_campaign(kronika: Kronika, campaign_id: str, missing: str) -> dict:
    """Whether Krönika holds the campaign `campaign_id` of a GameDay that
    `tumult gameday run` sent: a link to its GameDay, with the state and the
    environment of the campaign, or why not. `missing` is the reason when
    Krönika has no such campaign."""
    asked = _asked(kronika, f"/api/runs/{quote(campaign_id, safe='')}")
    if isinstance(asked, dict):
        return asked
    status, body = asked
    run = body.get("run") if isinstance(body, dict) else None
    if status != 200 or not isinstance(run, dict):
        return _not_held(status if status != 200 else 404, missing)
    params = run.get("params_json")
    environment = params.get("env") if isinstance(params, dict) else None
    gameday = quote(str(run.get("registry_id", "")), safe="")
    return {
        "saved": True,
        "url": f"{kronika.public_url}/gamedays/{gameday}",
        "state": run.get("state"),
        "environment": environment,
    }


def look_up(kronika: Kronika, run_id: str, missing: str) -> dict:
    """Whether Krönika holds the run `run_id`: a link to it, or why not.

    `missing` is the reason when Krönika answers that it has no such run.
    The Tour lab asks this for a run that tumult-mcp sent.
    """
    asked = _asked(kronika, f"/api/experiments/{quote(run_id, safe='')}")
    if isinstance(asked, dict):
        return asked
    status, _ = asked
    if status == 200:
        url = f"{kronika.public_url}/experiments/{quote(run_id, safe='')}"
        return {"saved": True, "url": url, "message": SAVED}
    return _not_held(status, missing)
