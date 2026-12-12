"""Local access guard: the lab answers a browser on this machine and nothing else."""

from urllib.parse import urlsplit

from fastapi import FastAPI, Request
from fastapi.exceptions import RequestValidationError
from fastapi.responses import JSONResponse
from pydantic import BaseModel, ConfigDict

from labkit.boundary import BodyLimit
from labkit.sessions import SessionStore

MAX_BODY = 32768
HEALTH_PATH = "/api/health"
LOCAL_HOSTS = frozenset({"localhost", "127.0.0.1", "::1"})
WRITE_METHODS = frozenset({"POST", "PUT", "PATCH", "DELETE"})
SECURITY_HEADERS = {
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
    "Referrer-Policy": "no-referrer",
    "Content-Security-Policy": "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'",
    "Permissions-Policy": "camera=(), microphone=(), geolocation=()",
}


class Payload(BaseModel):
    """A JSON body that refuses any field the lab does not know."""

    model_config = ConfigDict(extra="forbid")


def _answer(detail: str, status_code: int) -> JSONResponse:
    return JSONResponse({"detail": detail}, status_code=status_code)


def _hostname(host: str) -> str | None:
    try:
        return urlsplit("http://" + host).hostname
    except ValueError:
        return None


def refuse(request: Request, max_body: int = MAX_BODY) -> JSONResponse | None:
    """Return the answer that refuses a request from outside this machine.

    Returns None when the lab may serve the request.
    """
    host = request.headers.get("host", "")
    if _hostname(host) not in LOCAL_HOSTS:
        return _answer("Use localhost to access this lab.", 400)
    if request.method not in WRITE_METHODS:
        return None
    return _refuse_write(request, host, max_body)


def _refuse_write(request: Request, host: str, max_body: int) -> JSONResponse | None:
    origin = request.headers.get("origin")
    if request.headers.get("sec-fetch-site") == "cross-site" or (
        origin and origin != f"{request.url.scheme}://{host}"
    ):
        return _answer("Cross-origin requests are not allowed.", 403)
    try:
        size = int(request.headers.get("content-length", "0"))
    except ValueError:
        return _answer("Invalid request size.", 400)
    if size < 0 or size > max_body:
        return _answer("Request is too large.", 413)
    if request.method == "DELETE":
        return None
    if "content-length" not in request.headers:
        return _answer("Content-Length is required.", 411)
    if request.headers.get("content-type", "").split(";")[0] != "application/json":
        return _answer("Send an application/json request.", 415)
    return None


def install_local_boundary(
    app: FastAPI, sessions: SessionStore, *, max_body: int = MAX_BODY
) -> None:
    """Guard every request, keep one session per browser, open only the health check.

    The order is fixed: the real body size first, then the host, origin and
    body checks, then the session, then the security headers on the answer.
    """
    app.state.sessions = sessions

    @app.exception_handler(RequestValidationError)
    async def validation_error(_request: Request, _error: RequestValidationError):
        return JSONResponse(
            {"detail": "Invalid request. Check the fields and try again."},
            status_code=422,
        )

    @app.middleware("http")
    async def local_boundary(request: Request, call_next):
        refused = refuse(request, max_body)
        if refused is not None:
            return refused
        if request.url.path == HEALTH_PATH and request.method == "GET":
            return await call_next(request)
        opened = sessions.open(request)
        if isinstance(opened, JSONResponse):
            return opened
        session, new_sid = opened
        request.state.session = session
        response = await call_next(request)
        response.headers.update(SECURITY_HEADERS)
        if new_sid is not None:
            sessions.set_cookie(response, new_sid, request)
        return response

    @app.get(HEALTH_PATH)
    async def health():
        return {"status": "ok"}

    app.add_middleware(BodyLimit, limit=max_body)
