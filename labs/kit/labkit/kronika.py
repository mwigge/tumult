"""Krönika, the web UI of Tumult, as the place where the runs of a lab land.

In the demo stack every lab run goes to Krönika. `tumult run` sends its
journal to the daemon itself (`TUMULT_DAEMON_URL` in the environment of the
run, with the token of the user lab-runner that the service lab-setup
wrote), and the traces of the run go to the collector. After the run the
lab asks Krönika for the run, so the lesson page says "Saved in Krönika"
with a link, or why not.

A lab with no `LAB_DAEMON_URL`, such as the standalone chaos lab, keeps its
runs to itself: they run with `--no-ingest`.

The settings come from the environment of the lab. They are the lab's own,
so a `TUMULT_DAEMON_URL` of the shell of a developer does not send runs:

    LAB_DAEMON_URL         the daemon, as the lab reaches it
    LAB_DAEMON_TOKEN_FILE  the file that holds the token of lab-runner
    LAB_KRONIKA_URL        Krönika, as the browser of the learner reaches it
    LAB_OTLP_ENDPOINT      the collector, for the traces of the runs
"""

import os
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import NamedTuple
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlsplit
from urllib.request import (
    HTTPRedirectHandler,
    ProxyHandler,
    Request,
    build_opener,
)

from labkit import journal_reader

TOKEN_PREFIX = "kro_"
TIMEOUT_S = 5
LOG_TAIL_BYTES = 65536
NOT_STORED = "the run was not stored: "
JOURNAL_AT = " Its journal is at "
SAVED = "Saved in Krönika."
RESTART = "Run make demo again: the service lab-setup makes a new token."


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


def _run_id(journal: Path | None) -> str | None:
    """The run id the journal holds; None when there is no journal or no id."""
    if journal is None:
        return None
    try:
        document = journal_reader.read_toon(journal.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError):
        return None
    run_id = document.get("experiment_id") if isinstance(document, dict) else None
    return run_id if isinstance(run_id, str) and run_id.strip() else None


def _why_not_stored(log: Path) -> str | None:
    """What `tumult run` said when it did not store the run, from its log."""
    try:
        with log.open("rb") as handle:
            handle.seek(max(0, log.stat().st_size - LOG_TAIL_BYTES))
            tail = handle.read().decode("utf-8", errors="replace")
    except OSError:
        return None
    lines = [line for line in tail.splitlines() if line.startswith(NOT_STORED)]
    if not lines:
        return None
    return lines[-1].removeprefix(NOT_STORED).split(JOURNAL_AT, 1)[0]


def _ask(kronika: Kronika, run_id: str) -> int:
    """The HTTP status of the daemon for the run `run_id`."""
    request = Request(f"{kronika.url}/api/experiments/{quote(run_id, safe='')}")
    request.add_unredirected_header("Authorization", "Bearer " + kronika.token())
    try:
        # The address is the daemon of the stack, set by the compose file.
        with OPENER.open(request, timeout=TIMEOUT_S) as response:  # nosec B310
            return int(response.status)
    except HTTPError as error:
        return error.code


def arrival(
    kronika: Kronika, journal: Path | None, log: Path, refusal: str | None = None
) -> dict:
    """Whether Krönika holds the run: a link to it, or the reason it does not.

    `refusal` is the reason the run was not sent, from `sending`.
    """
    if refusal:
        return _not_saved(
            f"The run was not sent to Krönika: {refusal}. Start the stack "
            "with make demo: the service lab-setup writes the token."
        )
    run_id = _run_id(journal)
    if run_id is None:
        return _not_saved(
            "The run left no journal with a run id, so there was nothing to "
            "send to Krönika."
        )
    why = _why_not_stored(log)
    if why:
        return look_up(kronika, run_id, f"Krönika did not store the run: {why}")
    return look_up(
        kronika,
        run_id,
        "Krönika has no record of this run. The log of the run (tumult.log) "
        "says why.",
    )


def look_up(kronika: Kronika, run_id: str, missing: str) -> dict:
    """Whether Krönika holds the run `run_id`: a link to it, or why not.

    `missing` is the reason when Krönika answers that it has no such run.
    The Tour lab asks this for a run that tumult-mcp sent.
    """
    try:
        status = _ask(kronika, run_id)
    except Unavailable as error:
        return _not_saved(f"The run was not sent to Krönika: {error}. {RESTART}")
    except (URLError, OSError) as error:
        reason = getattr(error, "reason", error)
        return _not_saved(
            f"Krönika did not answer at {kronika.url} ({reason}). Start the "
            "demo stack with make demo."
        )
    if status == 200:
        url = f"{kronika.public_url}/experiments/{quote(run_id, safe='')}"
        return {"saved": True, "url": url, "message": SAVED}
    if status in {401, 403}:
        return _not_saved(
            f"Krönika refused the token of the labs (HTTP {status}). {RESTART}"
        )
    if status != 404:
        return _not_saved(
            f"Krönika answered HTTP {status} when the lab asked for the run."
        )
    return _not_saved(missing)
