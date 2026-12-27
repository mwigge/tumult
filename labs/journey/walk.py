"""The first-time journey of the learn labs, walked in a browser.

`make lab-check` runs it through labs/journey/run.sh, once the lessons and
the separation checks have passed. The journey is one path: the labs
shell, the first lesson of the Tour, its run approved in Krönika and back, the
chaos lab, its first lesson (predict, run, verdict) and its run in
Krönika, Reset the lab, and where to go next. The walk follows the path
in the light and the dark theme, at 1440 and 390 px wide, and saves a
picture of each step as <theme>-<width>-<number>-<step>.png.

It takes the stack as make lab-check gives it:

    LAB_SHELL_URL   the labs shell, such as http://127.0.0.1:8088
    KRONIKA_URL     Krönika, such as http://127.0.0.1:14318
    LAB_ENV_FILE    the .env of the stack, with KRONIKA_BOOTSTRAP_TOKEN

Both addresses must be on this machine (localhost or 127.0.0.1), and the
browser reaches these two and nothing else.

Krönika asks for a sign in. The password of admin in .env is for the first
sign in only: it must be changed then, and the printed one would stop
working. So the walk signs in as a user of its own. The first lesson of the
Tour asks for a run as the user demo-tour, and an admin approves it. So the
walk makes the user lab-journey (role admin, every environment) with the
token of admin, gives it a new one-time password before each walk, signs in
with it as a first-time user does (the form for a new password too),
approves the run on its page, and disables the user at the end.

The docs pictures show what a reader sees, who signs in as admin. For them,
`--admin FILE` walks as admin, with the password of .env. That works once,
on a stack where admin never signed in. The new password goes to FILE.

The walk runs in a child process, and ends within --timeout seconds (1200
by default): once the time is up, the walk stops its child and the browser
with it, names the step it was in, and disables the user.

Exit 0 when every step passes. Exit 1 when a step fails, or the time is up:
the last line names the theme, the width and the step. Exit 2 for a wrong
argument, or for a stack the walk cannot use.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import secrets
import signal
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, urlsplit

HERE = Path(__file__).resolve().parent
SHOTS = HERE / "shots"
THEMES = ("light", "dark")
WIDTHS = (1440, 390)
HEIGHT = 900
LOOPBACK = frozenset({"localhost", "127.0.0.1"})
# The user the walk signs in to Krönika as. An admin approves a run of tier
# T3, as each run of the Tour is.
USER = "lab-journey"
ROLE = "admin"
TOKEN_KEY = "KRONIKA_BOOTSTRAP_TOKEN"
PASSWORD_KEY = "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD"
# How long the walk waits for a page, and for a run of a lesson, in ms.
STEP_MS = 30_000
RUN_MS = 240_000
# The whole walk ends within this many seconds, by default.
TIMEOUT_S = 1200
# Set in the environment of the child process that walks.
CHILD = "LAB_JOURNEY_CHILD"
# The prediction of the first chaos lesson that the run proves right.
BREAKS = "It breaks while the fault is on."
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


@dataclass(frozen=True)
class Step:
    """One step of the journey: its name, and what a learner does in it."""

    name: str
    does: str


# The journey, in order. The docs page "Your first hour with Tumult" has a
# picture place for each step; a test keeps the two the same.
STEPS = (
    Step("shell", "Open the labs shell: it starts with the tour"),
    Step("tour", "Take the tour: its first lesson is open"),
    Step("tour-run", "Run the first lesson: it asks, and waits for a person"),
    Step("kronika-sign-in", "Open the request in Krönika: it asks for a sign in"),
    Step("kronika-new-password", "Sign in for the first time: set a new password"),
    Step("kronika-run", "Sign in again and approve the run: it runs"),
    Step("back-to-tour", "Back in the tour: the run is saved in Krönika"),
    Step("chaos", "All labs, then the chaos lab: Tumult and the sandbox are ready"),
    Step("chaos-predict", "Pick the first lesson and predict what the fault does"),
    Step("chaos-run", "Run the lesson: the shell names the lab that runs"),
    Step("chaos-verdict", "Read the verdict, the prediction and the journal checks"),
    Step("chaos-kronika", "Open the run of the lesson in Krönika"),
    Step("reset", "Reset the lab: its target is set back"),
    Step("next", "All labs: where to go next"),
)


class Unusable(Exception):
    """The arguments or the stack do not let the walk start (exit 2)."""


class StepFailed(Exception):
    """A step of the journey did not go as a learner needs it to (exit 1).

    `detail` holds the lines of the error after its first, such as the call
    log of Playwright.
    """

    def __init__(self, message: str, detail: Sequence[str] = ()) -> None:
        super().__init__(message)
        self.detail = tuple(detail)


def shot_name(theme: str, width: int, number: int, step: str) -> str:
    """The file of the picture of a step, such as light-1440-03-tour-run.png."""
    return f"{theme}-{width}-{number:02d}-{step}.png"


def env_value(path: Path, key: str) -> str:
    """The last value of `key` in the .env file at `path`, or '', as
    make lab-check reads it."""
    values = [
        line.split("=", 1)[1].strip()
        for line in path.read_text().splitlines()
        if line.startswith(key + "=")
    ]
    return values[-1] if values else ""


def loopback(url: str, name: str) -> str:
    """`url` without its last slash, when it is an http address of this
    machine with a port; else Unusable names the setting."""
    parts = urlsplit(url)
    try:
        port = parts.port
    except ValueError:
        port = None
    if parts.scheme != "http" or parts.hostname not in LOOPBACK or port is None:
        raise Unusable(
            f"{name} must be an address of this machine, such as "
            f"http://127.0.0.1:8088, not {url!r}."
        )
    if parts.path.strip("/") or parts.query or parts.fragment:
        raise Unusable(f"{name} must name the address only, not {url!r}.")
    return f"http://{parts.hostname}:{port}"


@dataclass(frozen=True)
class Stack:
    """The labs shell and the Krönika of the stack, and the token and the
    first password of admin."""

    shell: str
    kronika: str
    admin_token: str = field(repr=False)
    admin_password: str = field(repr=False, default="")

    @classmethod
    def from_env(cls, environ: Mapping[str, str]) -> Stack:
        names = ("LAB_SHELL_URL", "KRONIKA_URL", "LAB_ENV_FILE")
        missing = [name for name in names if not environ.get(name, "").strip()]
        if missing:
            raise Unusable(
                f"Set {', '.join(missing)}. make lab-check sets them for the "
                "stack it started."
            )
        env_file = Path(environ["LAB_ENV_FILE"])
        if not env_file.is_file():
            raise Unusable(f"LAB_ENV_FILE names no file: {env_file}.")
        token = env_value(env_file, TOKEN_KEY)
        if not token:
            raise Unusable(
                f"{env_file} has no {TOKEN_KEY}. Start the stack with make demo."
            )
        return cls(
            loopback(environ["LAB_SHELL_URL"].strip(), "LAB_SHELL_URL"),
            loopback(environ["KRONIKA_URL"].strip(), "KRONIKA_URL"),
            token,
            env_value(env_file, PASSWORD_KEY),
        )

    def ports(self) -> set[int]:
        return {urlsplit(self.shell).port or 0, urlsplit(self.kronika).port or 0}

    def reaches(self, url: str) -> bool:
        """Whether the browser may load `url`: the shell or Krönika, by
        either name of this machine, or data the page made itself."""
        parts = urlsplit(url)
        if parts.scheme in {"data", "blob"}:
            return True
        try:
            port = parts.port
        except ValueError:
            return False
        return (
            parts.scheme == "http"
            and parts.hostname in LOOPBACK
            and port in self.ports()
        )

    def is_kronika(self, url: str) -> bool:
        parts = urlsplit(url)
        return parts.hostname in LOOPBACK and parts.port == urlsplit(self.kronika).port


@dataclass(frozen=True)
class Walk:
    """One walk of the journey: a theme and a width."""

    theme: str
    width: int

    @property
    def name(self) -> str:
        return f"{self.theme}, {self.width} px"


@dataclass(frozen=True)
class Account:
    """Who signs in to Krönika for the first time: the name, the one-time
    password, and the file that keeps the new one, if any."""

    name: str
    password: str = field(repr=False)
    keep: Path | None = None


def admin_account(stack: Stack, keep: Path) -> Account:
    """admin, with the password of .env. Its new password goes to `keep`."""
    if not stack.admin_password:
        raise Unusable(
            f"The .env of the stack has no {PASSWORD_KEY}. Start the stack with "
            "make demo."
        )
    return Account("admin", stack.admin_password, keep)


def walks_of(themes: Sequence[str], widths: Sequence[int]) -> list[Walk]:
    """Each theme at each width, the wide ones first."""
    return [Walk(theme, width) for width in widths for theme in themes]


def parse(argv: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="labs/journey/run.sh",
        description="Walk the first-time journey of the learn labs in a browser.",
    )
    parser.add_argument("--list", action="store_true", help="print the steps and stop")
    parser.add_argument(
        "--theme", choices=THEMES, help="walk in this theme only (default: both)"
    )
    parser.add_argument(
        "--width",
        type=int,
        choices=WIDTHS,
        help="walk at this width only (default: both)",
    )
    parser.add_argument(
        "--shots",
        type=Path,
        default=SHOTS,
        help="the folder for the pictures (default: labs/journey/shots)",
    )
    parser.add_argument(
        "--timeout",
        type=int,
        default=TIMEOUT_S,
        help=f"end the walk after this many seconds (default: {TIMEOUT_S})",
    )
    parser.add_argument(
        "--admin",
        type=Path,
        metavar="FILE",
        help="walk as admin, once, on a stack where admin never signed in, and "
        "save the new password in FILE (needs --theme and --width)",
    )
    args = parser.parse_args(argv)
    if args.timeout < 1:
        parser.error("--timeout must be 1 second or more")
    if args.admin and not (args.theme and args.width):
        parser.error("--admin walks once: name the --theme and the --width")
    return args


# Krönika, with the token of admin.


def ask(stack: Stack, method: str, path: str, body: Any = None) -> tuple[int, Any]:
    """The status and the JSON answer of a request to Krönika as admin."""
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(stack.kronika + path, data=data, method=method)
    request.add_header("Authorization", "Bearer " + stack.admin_token)
    if data is not None:
        request.add_header("Content-Type", "application/json")
    try:
        with OPENER.open(request, timeout=30) as answer:
            status, text = answer.status, answer.read().decode()
    except urllib.error.HTTPError as error:
        status, text = error.code, error.read().decode()
    except OSError as error:
        raise Unusable(
            f"Krönika did not answer at {stack.kronika} ({error})."
        ) from None
    try:
        return status, json.loads(text) if text else {}
    except ValueError:
        return status, {"detail": text[:200]}


def find_user(stack: Stack) -> str | None:
    """The id of the user lab-journey, or None when Krönika has none."""
    status, users = ask(stack, "GET", "/api/users")
    if status != 200:
        raise Unusable(f"admin cannot list the users of Krönika ({status}).")
    for user in users.get("users", []):
        if user.get("username") == USER:
            return str(user["id"])
    return None


def journey_user(stack: Stack) -> str:
    """The id of the user lab-journey, made by admin when it is missing. One
    of an older walk only read, so it gets the role."""
    found = find_user(stack)
    if found is not None:
        status, said = ask(stack, "POST", f"/api/users/{found}/role", {"role": ROLE})
        if status != 200:
            raise Unusable(f"admin cannot make {USER} an {ROLE} ({status}: {said}).")
        return found
    status, made = ask(
        stack,
        "POST",
        "/api/users",
        {"username": USER, "role": ROLE, "password": secrets.token_hex(16)},
    )
    if status != 201:
        raise Unusable(f"admin cannot make the user {USER} in Krönika ({status}).")
    return str(made["id"])


def one_time_password(stack: Stack, user: str) -> str:
    """Give the user a new one-time password, and let it sign in."""
    password = secrets.token_hex(16)
    for path, body in (
        (f"/api/users/{user}/password", {"password": password}),
        (f"/api/users/{user}/disable", {"disabled": False}),
    ):
        status, said = ask(stack, "POST", path, body)
        if status != 200:
            raise Unusable(f"Krönika refused {path} ({status}: {said}).")
    return password


def disable(stack: Stack, user: str) -> None:
    status, said = ask(stack, "POST", f"/api/users/{user}/disable", {"disabled": True})
    if status != 200:
        print(f"  WARN  the user {USER} stays enabled in Krönika ({status}: {said})")


# The steps.


@dataclass
class State:
    """What the steps of one walk share."""

    stack: Stack
    walk: Walk
    account: Account
    page: Any
    kronika: Any = None
    request: str = ""
    tour_run: str = ""
    chaos_run: str = ""
    errors: list[str] = field(default_factory=list)
    # The new password, once the walk set one.
    password: str = field(default="", repr=False)

    @property
    def tour_url(self) -> str:
        return self.stack.shell + "/tour/"

    @property
    def chaos_url(self) -> str:
        return self.stack.shell + "/chaos/"

    def watch(self, page: Any) -> Any:
        page.on("pageerror", lambda error: self.errors.append(str(error)))
        return page


def check(ok: bool, text: str) -> None:
    if not ok:
        raise StepFailed(text)


def to_top(locator: Any) -> None:
    """Scroll the page so `locator` is at its top, for the picture of the step."""
    locator.evaluate("element => element.scrollIntoView({block: 'start'})")


def run_link(state: State, href: str | None, lab: str) -> str:
    """The id of the run that a link of a lab opens in Krönika, once the
    link goes to the Krönika of this stack and names the lab to go back to."""
    check(bool(href), "the page has no link to the run in Krönika")
    parts = urlsplit(href or "")
    check(
        state.stack.is_kronika(href or ""),
        f"the run link goes to another Krönika than the one of this stack: {href}",
    )
    found = re.fullmatch(r"/experiments/([^/]+)", parts.path)
    check(found is not None, f"the run link is not the page of a run: {href}")
    check(
        parse_qs(parts.query).get("lab") == [lab],
        f"the run link does not name the lab to go back to ({lab}): {href}",
    )
    return found.group(1) if found else ""


def request_path(state: State, href: str | None) -> str:
    """The path of the page of the request in the Krönika of this stack."""
    check(bool(href), "the page has no link to the request in Krönika")
    check(
        state.stack.is_kronika(href or ""),
        f"the request link goes to another Krönika than the one of this stack: {href}",
    )
    path = urlsplit(href or "").path
    check(
        re.fullmatch(r"/runs/[^/]+", path) is not None,
        f"the request link is not the page of a run: {href}",
    )
    return path


def step_shell(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    page.goto(state.stack.shell + "/")
    expect(page.get_by_role("heading", name="Start with the tour.")).to_be_visible()
    expect(page.get_by_role("link", name=re.compile("Take the tour"))).to_be_visible()
    expect(page.locator("#running")).to_be_hidden()


def step_tour(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    page.get_by_role("link", name=re.compile("Take the tour")).click()
    page.wait_for_url(state.tour_url)
    expect(page.get_by_role("heading", name="Take the tour.")).to_be_visible()
    expect(
        page.get_by_role("heading", name="Run your first experiment")
    ).to_be_visible()
    expect(page.locator("#mcp-status")).to_contain_text("tumult-mcp ready")
    expect(page.locator("#kronika-status-line")).to_contain_text("saved in Krönika")


def step_tour_run(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    run = page.get_by_role("button", name="Run the lesson", exact=True)
    expect(run).to_be_disabled()
    page.get_by_label(re.compile("I understand this breaks a part")).check()
    expect(run).to_be_enabled()
    run.click()
    expect(
        page.get_by_role("heading", name="A person approves this run")
    ).to_be_visible(timeout=RUN_MS)
    link = page.get_by_role("link", name="Open the request in Krönika")
    state.request = request_path(state, link.get_attribute("href"))
    expect(page.locator("#run-said")).to_contain_text("No step ran yet")
    to_top(page.locator("#result-panel"))


def step_kronika_sign_in(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    with page.context.expect_page() as opened:
        page.get_by_role("link", name="Open the request in Krönika").click()
    kronika = state.watch(opened.value)
    state.kronika = kronika
    kronika.wait_for_url(re.compile(r"/login\?next="))
    expect(kronika.get_by_label("Username")).to_be_visible()
    kronika.get_by_label("Username").fill(state.account.name)
    kronika.get_by_label("Password", exact=True).fill(state.account.password)


def step_kronika_new_password(state: State) -> None:
    from playwright.sync_api import expect

    kronika = state.kronika
    kronika.get_by_role("button", name="Sign in", exact=True).click()
    expect(kronika.get_by_label("New password", exact=True)).to_be_visible()
    state.password = secrets.token_hex(16)
    kronika.get_by_label("New password", exact=True).fill(state.password)
    kronika.get_by_label("Confirm new password").fill(state.password)


def keep_password(path: Path, password: str) -> None:
    """Save the new password in a file that only its owner reads."""
    path.touch(mode=0o600)
    path.write_text(json.dumps({"password": password}), encoding="utf-8")


def step_kronika_run(state: State) -> None:
    from playwright.sync_api import expect

    kronika = state.kronika
    kronika.get_by_role("button", name="Set new password").click()
    expect(kronika.get_by_role("status")).to_contain_text("Your password is changed")
    if state.account.keep:
        keep_password(state.account.keep, state.password)
    kronika.get_by_label("Username").fill(state.account.name)
    kronika.get_by_label("Password", exact=True).fill(state.password)
    kronika.get_by_role("button", name="Sign in", exact=True).click()
    kronika.wait_for_url(re.compile(re.escape(state.request)))
    expect(kronika.get_by_text("demo-tour").first).to_be_visible()
    kronika.get_by_role("button", name="Approve", exact=True).click()
    expect(kronika.get_by_text("Approved", exact=False).first).to_be_visible(
        timeout=RUN_MS
    )


def step_back_to_tour(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    page.bring_to_front()
    expect(
        page.get_by_role("heading", name="Saved in Krönika", exact=True)
    ).to_be_visible(timeout=RUN_MS)
    expect(page.locator("#run-verdict")).to_contain_text("went as planned")
    link = page.get_by_role("link", name="Open the run in Krönika")
    state.tour_run = run_link(state, link.get_attribute("href"), state.tour_url)
    expect(
        page.get_by_role("button", name=re.compile("^Next lesson: "))
    ).to_be_visible()
    # Krönika shows the run, and links back to the tour.
    kronika = state.kronika
    kronika.goto(link.get_attribute("href"))
    expect(kronika.locator(".page-head")).to_contain_text(state.tour_run)
    back = kronika.get_by_role("link", name="Back to the lab", exact=True)
    expect(back).to_have_attribute("href", state.tour_url)
    back.click()
    kronika.wait_for_url(state.tour_url)
    expect(kronika.get_by_role("heading", name="Take the tour.")).to_be_visible()
    # The first tab has the run of the learner, so the second one goes.
    kronika.close()
    state.kronika = None
    page.bring_to_front()
    to_top(page.locator("#result-panel"))


def step_chaos(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    page.get_by_role("link", name="All labs", exact=True).click()
    page.wait_for_url(state.stack.shell + "/")
    page.get_by_role("link", name=re.compile("^Chaos lab")).click()
    page.wait_for_url(state.chaos_url)
    expect(page.locator("#engine-status")).to_contain_text("ready")
    expect(page.locator("#target-status")).to_contain_text("responding")
    expect(page.get_by_role("link", name="All labs", exact=True)).to_be_visible()


def step_chaos_predict(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    first = page.locator(".lesson-card").first
    expect(first.locator(".scenario-number")).to_have_text("LESSON 01")
    title = first.locator("strong").inner_text()
    first.click()
    expect(page.locator("#selected-title")).to_have_text(title)
    page.get_by_label(BREAKS, exact=True).check()
    page.get_by_label(re.compile("I understand this changes only")).check()
    expect(
        page.get_by_role("button", name="Run experiment", exact=True)
    ).to_be_enabled()
    to_top(page.locator("#prediction"))


def busy_said(state: State, line: Any, text: str) -> None:
    """Check that `line` says `text` while the chaos lab runs. A run that
    ended before the page loaded leaves nothing to check, and the walk says
    so; a page that says something else while the run goes on fails."""
    said = (line.text_content() or "").strip()
    if said == text:
        return
    running = state.page.request.get(state.stack.shell + "/api/labs").json()
    check(
        running.get("running") is None,
        f"the page says {said!r} while the chaos lab runs, not {text!r}",
    )
    print(
        "        note: the run ended before the page loaded, so the page has no "
        "run to name",
        flush=True,
    )


def step_chaos_run(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    page.get_by_role("button", name="Run experiment", exact=True).click()
    # First the lab resets its target and prepares the run, then it runs.
    expect(page.locator("#run-description")).to_contain_text("in progress · running")
    # While it runs, the shell names the lab that runs, and the tour waits.
    other = state.watch(page.context.new_page())
    try:
        other.goto(state.stack.shell + "/")
        expect(other.locator("#labs .scenario-card").first).to_be_visible()
        busy_said(
            state,
            other.locator("#running"),
            "The chaos lab is running an experiment. Open it to follow the run.",
        )
        other.goto(state.tour_url)
        expect(other.locator("#mcp-status")).to_contain_text("ready")
        busy_said(
            state,
            other.locator("#run-help"),
            "The chaos lab is running an experiment. Wait until it ends, or stop "
            "it there.",
        )
    finally:
        other.close()
    page.bring_to_front()
    to_top(page.locator("#run-panel"))


def step_chaos_verdict(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    expect(page.locator("#run-status")).to_have_text("completed", timeout=RUN_MS)
    expect(page.locator("#verdict-title")).to_contain_text("deviated", ignore_case=True)
    expect(page.locator("#prediction-result")).to_contain_text("Right.")
    rows = page.get_by_role("list", name="Journal checks").get_by_role("listitem")
    expect(rows.first).to_be_visible()
    for row in rows.all():
        expect(row).to_contain_text("Pass")
    expect(
        page.get_by_role("heading", name="Saved in Krönika", exact=True)
    ).to_be_visible()
    expect(page.locator("#next-step")).to_have_text(re.compile("^Next lesson: "))
    link = page.get_by_role("link", name="Open the run in Krönika")
    state.chaos_run = run_link(state, link.get_attribute("href"), state.chaos_url)
    to_top(page.locator("#verdict-panel"))


def step_chaos_kronika(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    with page.context.expect_page() as opened:
        page.get_by_role("link", name="Open the run in Krönika").click()
    kronika = state.watch(opened.value)
    state.kronika = kronika
    # Signed in already: the page of the run opens at once.
    kronika.wait_for_url(
        re.compile(rf"/experiments/{re.escape(state.chaos_run)}\?lab=")
    )
    expect(kronika.locator(".page-head")).to_contain_text(state.chaos_run)
    expect(kronika.get_by_role("heading", level=1)).to_have_text(re.compile("^lab "))
    expect(
        kronika.get_by_role("link", name="Back to the lab", exact=True)
    ).to_have_attribute("href", state.chaos_url)


def step_reset(state: State) -> None:
    from playwright.sync_api import expect

    state.kronika.close()
    state.kronika = None
    page = state.page
    page.bring_to_front()
    page.get_by_role("button", name="Reset the lab", exact=True).click()
    expect(page.locator("#reset-status")).to_have_text(re.compile("^Reset done: "))
    to_top(page.locator("#reset-panel"))


def step_next(state: State) -> None:
    from playwright.sync_api import expect

    page = state.page
    page.get_by_role("link", name="All labs", exact=True).click()
    page.wait_for_url(state.stack.shell + "/")
    expect(page.get_by_role("heading", name="The labs", exact=True)).to_be_visible()
    expect(page.locator("#labs .scenario-card").first).to_be_visible()
    expect(page.get_by_role("link", name=re.compile("Open Krönika"))).to_be_visible()
    expect(page.locator("#running")).to_be_hidden()
    to_top(page.get_by_role("heading", name="The labs", exact=True))


ACTIONS: dict[str, Callable[[State], None]] = {
    "shell": step_shell,
    "tour": step_tour,
    "tour-run": step_tour_run,
    "kronika-sign-in": step_kronika_sign_in,
    "kronika-new-password": step_kronika_new_password,
    "kronika-run": step_kronika_run,
    "back-to-tour": step_back_to_tour,
    "chaos": step_chaos,
    "chaos-predict": step_chaos_predict,
    "chaos-run": step_chaos_run,
    "chaos-verdict": step_chaos_verdict,
    "chaos-kronika": step_chaos_kronika,
    "reset": step_reset,
    "next": step_next,
}


def fits(page: Any) -> bool:
    """Whether the page has no sideways scroll, once its width holds still."""
    for _ in range(10):
        if page.evaluate("document.documentElement.scrollWidth <= window.innerWidth"):
            return True
        time.sleep(0.5)
    return False


def picture(page: Any, path: Path) -> None:
    """Save a picture of the page of a step that failed, or say why not."""
    from playwright.sync_api import Error as PlaywrightError

    try:
        page.screenshot(path=str(path))
    except PlaywrightError as error:
        print(f"        no picture of the failed step: {error}", flush=True)


def walk_once(
    browser: Any, stack: Stack, account: Account, walk: Walk, shots: Path
) -> None:
    """Walk the journey once as `account`, in the theme and at the width of
    `walk`."""
    from playwright.sync_api import Error as PlaywrightError

    context = browser.new_context(
        viewport={"width": walk.width, "height": HEIGHT},
        color_scheme=walk.theme,
        locale="en-GB",
    )
    context.set_default_timeout(STEP_MS)
    # Krönika starts dark until a user picks a theme with its theme button,
    # which saves the choice. The walk saves the theme of the walk the same
    # way, on the pages of Krönika only.
    context.add_init_script(
        "try { if (location.port === %s) localStorage.setItem('tumult.theme', %s) }"
        " catch (error) { console.warn(error) }"
        % (json.dumps(str(urlsplit(stack.kronika).port)), json.dumps(walk.theme))
    )
    # The stack of the check and nothing else.
    context.route(
        "**/*",
        lambda route: (
            route.continue_() if stack.reaches(route.request.url) else route.abort()
        ),
    )
    state = State(stack, walk, account, None)
    state.page = state.watch(context.new_page())
    try:
        for number, step in enumerate(STEPS, 1):
            where = f"{walk.name}, step {number:02d} {step.name} ({step.does})"
            try:
                ACTIONS[step.name](state)
                shown = state.kronika or state.page
                check(fits(shown), "the page scrolls sideways")
                check(not state.errors, f"the page threw: {'; '.join(state.errors)}")
                name = shot_name(walk.theme, walk.width, number, step.name)
                shown.screenshot(path=str(shots / name))
            except (StepFailed, AssertionError, PlaywrightError) as error:
                name = shot_name(walk.theme, walk.width, number, step.name + "-failed")
                picture(state.kronika or state.page, shots / name)
                lines = str(error).strip().splitlines() or ["no reason given"]
                raise StepFailed(f"{where}: {lines[0]}", lines[1:9]) from None
            print(f"  ok    {number:02d} {step.name}: {step.does}", flush=True)
    finally:
        context.close()


def need_playwright() -> None:
    """Unusable, with what to do, when this Python has no playwright."""
    try:
        import playwright.sync_api  # noqa: F401
    except ImportError as error:
        raise Unusable(
            "The journey needs a Python with playwright and its Chromium: set "
            f"LAB_BROWSER_PYTHON to one ({error})."
        ) from None


def walk_all(
    stack: Stack,
    walks: Sequence[Walk],
    shots: Path,
    chromium: str = "",
    admin: Path | None = None,
) -> None:
    """Walk each of `walks` in one browser. `chromium` is the browser to
    start, when it is not the one of Playwright. `admin` is the file for the
    new password of admin, when the walk is as admin."""
    from playwright.sync_api import expect, sync_playwright

    shots.mkdir(parents=True, exist_ok=True)
    expect.set_options(timeout=STEP_MS)
    account = admin_account(stack, admin) if admin else None
    user = None if account else journey_user(stack)
    options: dict[str, Any] = {"headless": True}
    if chromium:
        options["executable_path"] = chromium
    try:
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(**options)
            try:
                for walk in walks:
                    print(walk.name, flush=True)
                    who = account or Account(USER, one_time_password(stack, user))
                    walk_once(browser, stack, who, walk, shots)
            finally:
                browser.close()
    finally:
        if user is not None:
            disable(stack, user)


class Progress:
    """How far the child got, from the lines it prints: the walk it is in
    and the steps of it that passed."""

    def __init__(self) -> None:
        self.walk = ""
        self.passed = 0

    def follow(self, lines: Any) -> None:
        """Print each line of the child, and keep count of its steps."""
        for line in lines:
            print(line, end="", flush=True)
            text = line.rstrip("\n")
            if text.endswith(" px") and not text.startswith(" "):
                self.walk, self.passed = text, 0
            elif text.startswith("  ok    "):
                self.passed += 1

    def where(self) -> str:
        if not self.walk:
            return "before the first step"
        if self.passed >= len(STEPS):
            return f"{self.walk}, after the last step"
        step = STEPS[self.passed]
        return f"{self.walk}, step {self.passed + 1:02d} {step.name} ({step.does})"


def watch(
    command: Sequence[str], environ: Mapping[str, str], stack: Stack, seconds: int
) -> int:
    """Run the walk in a child process, and stop it, the browser with it,
    once `seconds` have passed. The exit code of the child, or 1 when the
    time was up."""
    child = subprocess.Popen(
        command,
        env={**environ, CHILD: "1"},
        stdout=subprocess.PIPE,
        text=True,
        start_new_session=True,
    )
    progress = Progress()
    reader = threading.Thread(target=progress.follow, args=(child.stdout,))
    reader.start()
    try:
        code = child.wait(timeout=seconds)
    except subprocess.TimeoutExpired:
        os.killpg(child.pid, signal.SIGKILL)
        child.wait()
        reader.join()
        print(
            f"FAIL  {progress.where()}: the journey took longer than {seconds} s, "
            "so it was stopped",
            flush=True,
        )
        user = find_user(stack)
        if user is not None:
            disable(stack, user)
        return 1
    reader.join()
    return code


def main(argv: Sequence[str], environ: Mapping[str, str]) -> int:
    args = parse(argv)
    if args.list:
        for number, step in enumerate(STEPS, 1):
            print(f"{number:02d} {step.name}: {step.does}")
        return 0
    walks = walks_of(
        (args.theme,) if args.theme else THEMES,
        (args.width,) if args.width else WIDTHS,
    )
    try:
        stack = Stack.from_env(environ)
        need_playwright()
        if environ.get(CHILD) != "1":
            command = [sys.executable, "-B", str(Path(__file__).resolve()), *argv]
            return watch(command, environ, stack, args.timeout)
        walk_all(
            stack,
            walks,
            args.shots,
            environ.get("PLAYWRIGHT_CHROMIUM_EXECUTABLE", ""),
            args.admin,
        )
    except Unusable as error:
        print(f"The journey cannot start: {error}", file=sys.stderr)
        return 2
    except StepFailed as error:
        for line in error.detail:
            print(f"        {line}", flush=True)
        print(f"FAIL  {error}", flush=True)
        return 1
    print(
        f"The journey passed: {len(walks)} walks of {len(STEPS)} steps. "
        f"Pictures: {args.shots}",
        flush=True,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:], os.environ))
