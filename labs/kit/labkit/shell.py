"""Web shell: the shared page assets at /kit and the lab's own page at /.

The shell is `shell.css` (the lab look) and `shell.js` (request, render and
tutor helpers). A lab page links `/kit/shell.css` and imports `/kit/shell.js`.
"""

from pathlib import Path

from fastapi import FastAPI
from fastapi.staticfiles import StaticFiles

WEB_DIR = Path(__file__).resolve().parent / "web"
SHELL_PATH = "/kit"


def mount_shell(app: FastAPI, web_dir: Path) -> None:
    """Serve the kit assets, then the lab page when its folder exists.

    The kit mount comes first, so a lab folder cannot shadow a kit asset.
    """
    app.mount(SHELL_PATH, StaticFiles(directory=WEB_DIR), name="kit")
    if web_dir.is_dir():
        app.mount("/", StaticFiles(directory=web_dir, html=True), name="web")
