#!/usr/bin/env python3
"""Run a browser walk of the learn labs and keep its pictures for the docs.

The walks of the labs (scripts/proof/<lab>/browser.py and
labs/journey/walk.py) take the pictures of the how-tos while they check the
lab. This runs one of them as it is, with a browser that takes pictures the
way shoot.mjs does: two pixels for each CSS pixel, light theme, en-GB,
Europe/Stockholm and no animation. The text of each page is read first: a
picture whose page holds a secret, an email address or a path of this
machine, or that does not show what its entry of shots.json says in `shows`,
is saved as <name>.failed.png, the walk goes on, and this exits 1.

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

import shots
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


def not_shown(page: Page, part: Locator | None, whole: bool, selectors) -> str | None:
    """The first of `selectors` that the picture would not show, or None. The
    picture is `part` of the page, the `whole` page, or else its window."""
    size = page.viewport_size or {"width": 0, "height": 0}
    area = part.bounding_box() if part else {"x": 0, "y": 0, **size}

    def seen(found: Locator) -> bool:
        box = found.bounding_box() if found.is_visible() else None
        if not box or not area:
            return False
        across = (
            box["x"] < area["x"] + area["width"] and area["x"] < box["x"] + box["width"]
        )
        down = (
            box["y"] < area["y"] + area["height"]
            and area["y"] < box["y"] + box["height"]
        )
        return whole or (across and down)

    for selector in selectors:
        if not any(seen(found) for found in page.locator(selector).all()):
            return selector
    return None


def as_docs_pictures(secrets: list[str], entries: dict[str, dict]) -> None:
    """Give every page of the walk the look of the docs pictures, and read
    each page before its picture. `entries` are those of shots.json by name."""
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

    def wrong(shown: Page, part: Locator | None, options: dict) -> str | None:
        held = private_text(shown.evaluate(TEXT), secrets)
        if held:
            return f"its page holds {held}"
        shows = entries.get(Path(options["path"]).stem, {}).get("shows", [])
        lost = not_shown(shown, part, options.get("full_page", False), shows)
        return lost and f"it does not show {lost}"

    def checked(shown: Page, part: Locator | None, options: dict) -> dict:
        size = shown.viewport_size or {"width": 0}
        fault = wrong(shown, part, options) if size["width"] >= NARROW else None
        if fault:
            path = Path(options["path"])
            failed.append(path.stem)
            print(f"   FAIL: {path.stem}: {fault}", flush=True)
            options = {**options, "path": str(path.with_suffix(".failed.png"))}
        return {"animations": "disabled", **options}

    Browser.new_context, Browser.new_page = context, page
    Page.screenshot = lambda self, **o: page_shot(self, **checked(self, None, o))
    Locator.screenshot = lambda self, **o: part_shot(
        self, **checked(self.page, self, o)
    )


def main() -> int:
    if len(sys.argv) < 2:
        sys.stderr.write(__doc__)
        return 2
    walk = Path(sys.argv[1]).resolve()
    entries = {shot["name"]: shot for shot in shots.load()["shots"]}
    as_docs_pictures(secrets_of(Path(os.environ["LAB_ENV_FILE"])), entries)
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
