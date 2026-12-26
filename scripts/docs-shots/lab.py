#!/usr/bin/env python3
"""Run a browser walk of the learn labs and keep its pictures for the docs.

The walks of the labs (scripts/proof/<lab>/browser.py and
labs/journey/walk.py) take the pictures of the how-tos while they check the
lab. This runs one of them as it is, with a browser that takes pictures the
way shoot.mjs does: two pixels for each CSS pixel, light theme, en-GB,
Europe/Stockholm and no animation. The text of each page is read first: a
picture whose page holds a secret, an email address or a path of this
machine is saved as <name>.failed.png, the walk goes on, and this exits 1.

The .env that LAB_ENV_FILE names gives the secrets to look for.

Usage: lab.py <walk.py> [argument of the walk ...]
"""

from __future__ import annotations

import getpass
import json
import os
import re
import runpy
import socket
import sys
from pathlib import Path

from playwright.sync_api import Browser, Locator, Page

HERE = Path(__file__).resolve().parent
# A window narrower than this is the phone of a walk; no page of the docs
# shows its pictures.
NARROW = 1000
LOOK = {
    "device_scale_factor": 2,
    "color_scheme": "light",
    "locale": "en-GB",
    "timezone_id": "Europe/Stockholm",
    "reduced_motion": "reduce",
}
# Krönika starts dark until a user picks a theme, which it saves.
LIGHT = (
    "try { localStorage.getItem('tumult.theme') ??"
    " localStorage.setItem('tumult.theme', 'light') }"
    " catch (error) { console.warn(error) }"
)
TEXT = """() => {
  const typed = [...document.querySelectorAll('input:not([type=password]), textarea')];
  return [document.body.innerText, ...typed.map((field) => field.value)].join('\\n');
}"""
failed: list[str] = []


def secrets_of(env_file: Path) -> list[str]:
    """The passwords and the tokens of the .env of the stack."""
    found = []
    for line in env_file.read_text(encoding="utf-8").splitlines():
        key, sep, value = line.partition("=")
        if sep and re.search(r"PASSWORD|TOKEN|SECRET", key) and len(value) >= 8:
            found.append(value)
    return found


def private_text(text: str, secrets: list[str]) -> str | None:
    """What the text holds that no picture may show, or None."""
    rules = json.loads((HERE / "private.json").read_text(encoding="utf-8"))
    for rule in rules:
        if re.search(rule["pattern"], text):
            return rule["name"]
    if any(secret in text for secret in secrets):
        return "a secret of the stack"
    words = set(re.split(r"[^\w.-]+", text))
    if words & {socket.gethostname(), getpass.getuser()}:
        return "a name of this machine"
    return None


def as_docs_pictures(secrets: list[str]) -> None:
    """Give every page of the walk the look of the docs pictures, and read
    each page before its picture."""
    new_context, new_page = Browser.new_context, Browser.new_page
    page_shot, part_shot = Page.screenshot, Locator.screenshot

    def context(self, **options):
        made = new_context(self, **{**LOOK, **options})
        made.add_init_script(LIGHT)
        return made

    def page(self, **options):
        made = new_page(self, **{**LOOK, **options})
        # The context, so the pages a link opens are light too.
        made.context.add_init_script(LIGHT)
        return made

    def checked(shown: Page, options: dict) -> dict:
        size = shown.viewport_size or {"width": 0}
        held = private_text(shown.evaluate(TEXT), secrets)
        if held and size["width"] >= NARROW:
            path = Path(options["path"])
            failed.append(path.stem)
            print(f"   FAIL: {path.stem}: its page holds {held}", flush=True)
            options = {**options, "path": str(path.with_suffix(".failed.png"))}
        return {"animations": "disabled", **options}

    Browser.new_context, Browser.new_page = context, page
    Page.screenshot = lambda self, **o: page_shot(self, **checked(self, o))
    Locator.screenshot = lambda self, **o: part_shot(self, **checked(self.page, o))


def main() -> int:
    if len(sys.argv) < 2:
        sys.stderr.write(__doc__)
        return 2
    walk = Path(sys.argv[1]).resolve()
    as_docs_pictures(secrets_of(Path(os.environ["LAB_ENV_FILE"])))
    sys.argv = [str(walk), *sys.argv[2:]]
    sys.path.insert(0, str(walk.parent))
    code = 0
    try:
        runpy.run_path(str(walk), run_name="__main__")
    except SystemExit as end:
        code = end.code if isinstance(end.code, int) else int(end.code is not None)
    if failed:
        print(f"{len(failed)} pictures failed: {' '.join(failed)}", flush=True)
    return code or int(bool(failed))


if __name__ == "__main__":
    sys.exit(main())
