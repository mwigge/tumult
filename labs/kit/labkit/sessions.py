"""Browser sessions: memory only, one per browser, with an expiry and a cap."""

import asyncio
import secrets
import time
from dataclasses import dataclass, field
from typing import TYPE_CHECKING

from starlette.requests import Request
from starlette.responses import JSONResponse, Response

if TYPE_CHECKING:
    from labkit.tutor import ProviderConfig

SESSION_TTL = 3600
MAX_SESSIONS = 128
SAFE_METHODS = frozenset({"GET", "HEAD", "OPTIONS"})


@dataclass
class Session:
    """An expiring, memory-only provider credential scoped to one browser."""

    touched: float = field(default_factory=time.monotonic)
    provider: "ProviderConfig | None" = None
    ask_lock: asyncio.Lock = field(default_factory=asyncio.Lock)
    requests: list[float] = field(default_factory=list)


class SessionStore:
    """Keep every session in memory, so a restart forgets every key."""

    def __init__(
        self, cookie: str, *, ttl: int = SESSION_TTL, capacity: int = MAX_SESSIONS
    ) -> None:
        self.cookie = cookie
        self.ttl = ttl
        self.capacity = capacity
        self._sessions: dict[str, Session] = {}

    def __len__(self) -> int:
        return len(self._sessions)

    def clear(self) -> None:
        self._sessions.clear()

    def open(self, request: Request) -> tuple[Session, str | None] | JSONResponse:
        """Find the browser's session, or start one on a safe request.

        Returns the session and the id of a new session (None when the browser
        already had one), or the answer that refuses the request.
        """
        now = time.monotonic()
        for key in list(self._sessions):
            if now - self._sessions[key].touched > self.ttl:
                del self._sessions[key]
        current = self._sessions.get(request.cookies.get(self.cookie, ""))
        new_sid = None
        if current is None:
            if request.method not in SAFE_METHODS:
                return JSONResponse(
                    {"detail": "Open or reload the lab before continuing."},
                    status_code=403,
                )
            if len(self._sessions) >= self.capacity:
                return JSONResponse(
                    {"detail": "Too many local sessions. Try again later."},
                    status_code=503,
                )
            new_sid = secrets.token_urlsafe(32)
            current = Session()
            self._sessions[new_sid] = current
        current.touched = now
        return current, new_sid

    def set_cookie(self, response: Response, sid: str, request: Request) -> None:
        """Set the session cookie for the path of the lab: `/` alone, or the
        path the shell gives the lab, so two labs never share a session."""
        response.set_cookie(
            self.cookie,
            sid,
            httponly=True,
            samesite="strict",
            max_age=self.ttl,
            path=request.scope.get("root_path") or "/",
            secure=request.url.scheme == "https",
        )
