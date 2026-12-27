"""Web shell: the shared page assets at /kit, the lab's own page at /, and
the one app that hosts every lab.

The shell is `shell.css` (the lab look) and `shell.js` (request, render and
tutor helpers). A lab page links `kit/shell.css` and imports `kit/shell.js`
relative to the page, so the page works alone at `/` and under the path the
shell gives it, such as `/chaos/`.

`create_shell` makes the one app of the learn labs: a home page at `/` that
lists the labs, and each lab under its own path. Every lab gets the same
`RunSlot`, so a learner runs one experiment at a time across the labs.
"""

import asyncio
import re
from collections.abc import AsyncIterator, Callable, Sequence
from contextlib import AsyncExitStack, asynccontextmanager
from dataclasses import dataclass
from pathlib import Path

from fastapi import FastAPI, Request
from fastapi.responses import FileResponse
from fastapi.staticfiles import StaticFiles

from labkit.access import HEALTH_PATH, SECURITY_HEADERS, refuse
from labkit.reset import SoftReset, add_reset_routes
from labkit.runs import RunSlot

WEB_DIR = Path(__file__).resolve().parent / "web"
SHELL_PATH = "/kit"
HOME_PAGE = WEB_DIR / "home.html"
LAB_PATH = re.compile(r"[a-z][a-z0-9-]{0,30}")
TAKEN_PATHS = frozenset({"api", "kit"})


def mount_shell(app: FastAPI, web_dir: Path) -> None:
    """Serve the kit assets, then the lab page when its folder exists.

    The kit mount comes first, so a lab folder cannot shadow a kit asset.
    """
    app.mount(SHELL_PATH, StaticFiles(directory=WEB_DIR), name="kit")
    if web_dir.is_dir():
        app.mount("/", StaticFiles(directory=web_dir, html=True), name="web")


@dataclass(frozen=True)
class Lab:
    """A lab the shell hosts.

    `path` is where the lab answers: `chaos` serves it at `/chaos/`.
    `title` and `summary` are what the home page shows. `make_app` builds the
    app of the lab with the run slot of the shell. `start` marks the lab the
    home page offers first, as the one next step of a new learner. `reset`
    is the soft reset of the Reset button of the lab page (labkit.reset);
    None for a lab with no Reset.
    """

    path: str
    title: str
    summary: str
    make_app: Callable[[RunSlot], FastAPI]
    start: bool = False
    reset: SoftReset | None = None


def _check_paths(labs: Sequence[Lab]) -> None:
    seen: set[str] = set()
    for lab in labs:
        if not LAB_PATH.fullmatch(lab.path) or lab.path in TAKEN_PATHS | seen:
            raise ValueError(
                f"The lab path {lab.path!r} must be a lower case name that no "
                "other lab, `api` or `kit` has."
            )
        seen.add(lab.path)
    if sum(lab.start for lab in labs) > 1:
        raise ValueError("The shell has one lab to start with at most.")


def create_shell(
    labs: Sequence[Lab],
    *,
    kronika_url: str | None = None,
    password: Callable[[], str | None] | None = None,
) -> FastAPI:
    """Host every lab in one app, with one run at a time across them.

    `kronika_url` is Krönika as the browser reaches it; the home page links
    to it. `password` gives the known password of a new demo, or None when
    its people have another one; `kit/sign-in.js` asks for it at
    `/api/sign-in`. Both are None when the stack has no Krönika.
    """
    _check_paths(labs)
    slot = RunSlot()
    hosted = [(lab, lab.make_app(slot)) for lab in labs]

    @asynccontextmanager
    async def lifespan(_shell: FastAPI) -> AsyncIterator[None]:
        # Starlette starts the top app only, so the shell starts each lab.
        async with AsyncExitStack() as stack:
            for _lab, app in hosted:
                await stack.enter_async_context(app.router.lifespan_context(app))
            yield

    shell = FastAPI(
        title="Tumult learn labs", lifespan=lifespan, docs_url=None, redoc_url=None
    )

    @shell.middleware("http")
    async def local_only(request: Request, call_next):
        refused = refuse(request)
        if refused is not None:
            return refused
        response = await call_next(request)
        response.headers.update(SECURITY_HEADERS)
        return response

    @shell.get(HEALTH_PATH)
    async def health():
        return {"status": "ok"}

    @shell.get("/api/labs")
    async def list_labs():
        return {
            "labs": [
                {
                    "path": f"{lab.path}/",
                    "title": lab.title,
                    "summary": lab.summary,
                    "start": lab.start,
                }
                for lab in labs
            ],
            "running": slot.holder,
            "kronika": kronika_url,
        }

    if password is not None:

        @shell.get("/api/sign-in")
        async def sign_in():
            return {"password": await asyncio.to_thread(password)}

    @shell.get("/")
    async def home():
        return FileResponse(HOME_PAGE)

    # The reset routes come before the mounts of the labs, so they answer first.
    for lab in labs:
        if lab.reset is not None:
            add_reset_routes(shell, f"/{lab.path}", lab.reset, slot, lab.title)
    shell.mount(SHELL_PATH, StaticFiles(directory=WEB_DIR), name="kit")
    for lab, app in hosted:
        shell.mount(f"/{lab.path}", app, name=lab.path)
    return shell
