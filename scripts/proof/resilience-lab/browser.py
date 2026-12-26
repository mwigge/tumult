"""The browser part of scripts/proof/resilience-lab/proof.sh: a learner opens
the labs shell, goes to the resilience lab, reads the lesson Payday
failover, predicts, runs it, reads the RTO and the RPO, the failed
checkouts of each window, what the outage cost the SLO and the checks, finds
the links to Krönika and sees the shop and the pair put back. Then A slow
third party and A timeout and a fallback: the shop paying at the payment
provider while it is slow, the p95 of each window, the promises and the
checks, and the shop and the provider put back. Then The GameDay: the run
sheet, the forecast, the shop switched between the runs, the score of the
day, the windows of the day, each run with the forecast, the checks, the
links to the GameDay and its runs, and the targets put back. Then Read the
evidence, which runs nothing: the learner follows its links to Krönika,
signs in as learner, reads the DR page of the shop, the SLO budget of
Payday failover, the p95 of the slow third party, the GameDay, and the
DORA view of Tumult Learning Lab with the rows of Art. 11(6), second
subparagraph, and Art. 9 and the plan scenarios, then answers the
questions, one wrong first, then each right. Then From budget to
evidence: the learner reads the advice panel, opens the SLO of the
checkout in Krönika, picks the heavy test and reads why the lab does not
start it in the band care, picks and runs the small test,
reads the advice at its start and the test advice of its SLO check, and
finds the run under Art. 25 of the DORA view of Tumult Learning Lab. Then
the page at the width of a phone.

It takes the pictures the how-tos name into OUT: resilience-payday.png,
resilience-payday-predict.png, resilience-payday-run.png,
resilience-payday-windows.png, resilience-payday-slo.png,
resilience-payday-checks.png, resilience-payday-after.png,
resilience-slow.png, resilience-slow-predict.png, resilience-slow-run.png,
resilience-slow-windows.png, resilience-slow-checks.png,
resilience-fallback.png, resilience-fallback-windows.png,
resilience-fallback-after.png, resilience-gameday.png,
resilience-gameday-sheet.png, resilience-gameday-forecast.png,
resilience-gameday-run.png, resilience-gameday-score.png,
resilience-gameday-windows.png, resilience-gameday-runs.png,
resilience-gameday-checks.png, resilience-gameday-after.png,
resilience-evidence.png, kronika-evidence-dr.png, kronika-evidence-slo.png,
kronika-evidence-p95.png, kronika-evidence-gameday.png,
kronika-evidence-switchover.png, kronika-evidence-art9.png,
kronika-evidence-scenarios.png, resilience-evidence-answers.png,
resilience-evidence-done.png, resilience-budget.png,
kronika-budget-slo.png, resilience-budget-refused.png,
resilience-budget-run.png, resilience-budget-checks.png,
kronika-budget-art25.png and resilience-phone.png, and
resilience-gameday-kronika.png, the first screen of the GameDay in Krönika.
To sign in to Krönika, admin gives learner a new one-time
password with the token of admin in the .env that LAB_ENV_FILE names.
Exits 1 on the first failed expectation. LABS_URL names another address of
the shell.

    LAB_ENV_FILE=.env python3 scripts/proof/resilience-lab/browser.py OUT
"""

import json
import os
import re
import secrets
import sys
import urllib.error
import urllib.request
from pathlib import Path

from playwright.sync_api import Page, expect, sync_playwright

# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

SHELL = os.environ.get("LABS_URL", ports.url("LABS_PORT"))
MANIFEST = Path(__file__).resolve().parents[3] / "resilience-lab/reslab/lessons.json"
LESSONS = json.loads(MANIFEST.read_text())["lessons"]
EVIDENCE = "Read the evidence"
BUDGET = "From budget to evidence"
BUDGET_LESSON = next(item for item in LESSONS if item["title"] == BUDGET)
HEAVY, SMALL = BUDGET_LESSON["predict"]["choices"]
SLO = "lab-checkout-availability"
EVIDENCE_LESSON = next(item for item in LESSONS if item["title"] == EVIDENCE)
READING = EVIDENCE_LESSON["reading"]
EVIDENCE_CARD = f'.lesson-card[data-lesson="{EVIDENCE_LESSON["id"]}"]'
LAB_LEI = "TMLT00LEARNLAB000165"
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
ANSWER = "A small part, well under 1 %"
SLOW_ANSWER = "About 420 ms: each checkout waits for the provider"
FALLBACK_ANSWER = "Close to the baseline of about 22 ms"
FORECAST = "RTO about 15 s and RPO under 5 s: both targets hold"
# A run of the lesson takes about two minutes, with the resets of the pair.
RUN_TIMEOUT_MS = 400000
# The GameDay takes about three minutes: the resets, a load of 100 s, and
# the resets after it.
DAY_TIMEOUT_MS = 600000
# The load of a slow third party lasts 30 s in windows of 2 s, and the
# provider is slow from the third window on.
SLOW_WINDOWS = 10


def targets_back(page: Page) -> None:
    """The box Your lab once the lab put the targets back after a run. The
    page reads the targets every 1.5 s."""
    for part, text in (
        ("#shop-status", "build 1.0.0, alone"),
        ("#primary-status", "The primary takes writes"),
        ("#standby-status", "The standby streams a copy"),
        ("#orders-status", "The orders app writes to lab-pg-primary"),
        ("#payment-status", "The payment provider answers, with no fault"),
    ):
        expect(page.locator(part)).to_contain_text(text, timeout=90000)


def payday(page: Page, out: Path) -> str:
    """Open, predict, run and read the lesson Payday failover; the link to
    its run in Krönika."""
    expect(page.locator(".lesson-card")).to_have_count(len(LESSONS))
    expect(page.locator("#lesson-title")).to_have_text("Payday failover")
    expect(page.locator("#lesson-load")).to_have_text("4 users for 60 s")
    expect(page.locator("#lesson-rto")).to_have_text("RTO target 30 s")
    expect(page.locator("#lesson-rpo")).to_have_text("RPO target 5 s")
    expect(page.locator("#lesson-slo")).to_have_text("SLO 99.5 % over 30 days")
    expect(page.locator("#lesson-steps li")).to_have_count(6)
    expect(page.locator("#lesson-promises li")).to_have_count(3)
    expect(page.locator("#run-start")).to_be_disabled()
    page.locator("#lesson-detail").screenshot(path=str(out / "resilience-payday.png"))

    page.get_by_label(ANSWER, exact=True).check()
    expect(page.locator("#run-start")).to_be_enabled()
    page.locator("#prediction").screenshot(
        path=str(out / "resilience-payday-predict.png")
    )
    page.get_by_role("button", name="Run the lesson").click()
    expect(page.locator("#run-status")).to_have_text("running")
    expect(page.locator("#shop-status")).to_contain_text(
        "calls the orders app", timeout=120000
    )
    page.locator("#run-panel").screenshot(path=str(out / "resilience-payday-run.png"))
    expect(page.locator("#run-status")).to_have_text(
        "completed", timeout=RUN_TIMEOUT_MS
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result")).to_contain_text("Right")

    expect(page.locator("#windows-panel")).to_be_visible()
    expect(page.locator("#windows-title")).to_have_text(
        "Failed checkouts in each window"
    )
    expect(page.locator(".window-bar.outage")).not_to_have_count(0)
    page.locator("#windows-panel").screenshot(
        path=str(out / "resilience-payday-windows.png")
    )
    expect(page.locator("#recovery .metric")).to_have_count(4)
    expect(page.locator("#slo-budget")).to_contain_text("The outage cost")
    expect(page.locator("#slo-rts")).to_contain_text(
        "does not cross the duration threshold"
    )
    page.locator("#run-panel").screenshot(path=str(out / "resilience-payday-slo.png"))
    expect(page.locator("#run-objectives li.pass")).to_have_count(3)
    expect(page.locator("#run-checks li.pass")).to_have_count(12)
    expect(page.locator("#run-checks")).to_contain_text("lab-pg-standby:5432")
    page.locator("#checks-panel").screenshot(
        path=str(out / "resilience-payday-checks.png")
    )
    expect(page.locator("#auditor-reading")).to_contain_text("Art. 11(6)")
    expect(page.locator("#kronika-title")).to_have_text("Saved in Krönika")
    expect(page.locator("#kronika-link")).to_be_visible()
    expect(page.locator("#dr-link")).to_be_visible()
    targets_back(page)
    page.locator(".system-status").screenshot(
        path=str(out / "resilience-payday-after.png")
    )
    expect(page.locator("#next-step")).to_have_text("Next lesson: A slow third party")
    return page.locator("#kronika-link").get_attribute("href") or ""


def run_slow(page: Page, build: str) -> None:
    """Run the open lesson of a slow payment provider, its answer chosen: the
    shop pays at the provider on `build` while the provider is slow."""
    expect(page.locator("#run-start")).to_be_enabled()
    page.get_by_role("button", name="Run the lesson").click()
    expect(page.locator("#run-status")).to_have_text("running")
    expect(page.locator("#shop-status")).to_contain_text(
        f"build {build} and pays at the payment provider", timeout=120000
    )
    expect(page.locator("#payment-status")).to_contain_text(
        "runs the fault latency", timeout=120000
    )


def slow_third_party(page: Page, out: Path) -> str:
    """Open, predict, run and read the lesson A slow third party; the link
    to its run in Krönika."""
    page.locator("#next-step").click()
    expect(page.locator("#lesson-title")).to_have_text("A slow third party")
    expect(page.locator("#lesson-load")).to_have_text("4 users for 30 s")
    expect(page.locator("#lesson-rto")).to_have_text("Shop build 1.0.0")
    expect(page.locator("#lesson-slo")).to_have_text("")
    expect(page.locator("#lesson-steps li")).to_have_count(6)
    expect(page.locator("#lesson-promises li")).to_have_count(2)
    expect(page.locator("#lesson-promises")).to_contain_text("p95 at most 50 ms")
    page.screenshot(path=str(out / "resilience-slow.png"))
    page.get_by_label(SLOW_ANSWER, exact=True).check()
    page.locator("#prediction").screenshot(
        path=str(out / "resilience-slow-predict.png")
    )
    run_slow(page, "1.0.0")
    page.locator(".system-status").screenshot(path=str(out / "resilience-slow-run.png"))
    expect(page.locator("#run-status")).to_have_text(
        "completed", timeout=RUN_TIMEOUT_MS
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result")).to_contain_text("Right")
    expect(page.locator("#windows-title")).to_have_text("The p95 of each window")
    over = page.locator(".window-bar.over")
    expect(over).not_to_have_count(0)
    if over.count() < SLOW_WINDOWS:
        raise AssertionError(f"only {over.count()} windows are over the promise")
    page.locator("#windows-panel").screenshot(
        path=str(out / "resilience-slow-windows.png")
    )
    expect(page.locator("#recovery .metric")).to_have_count(4)
    expect(page.locator("#recovery")).to_contain_text("Before the fault")
    expect(page.locator("#run-objectives li.fail")).to_have_count(1)
    expect(page.locator("#run-objectives li.pass")).to_have_count(1)
    expect(page.locator("#run-misses")).to_contain_text("p95 of the checkout")
    expect(page.locator("#run-checks li.pass")).to_have_count(6)
    expect(page.locator("#run-checks")).to_contain_text("payment.fallbacks is 0")
    page.locator("#checks-panel").screenshot(
        path=str(out / "resilience-slow-checks.png")
    )
    expect(page.locator("#auditor-reading")).to_contain_text("third_party_failure")
    expect(page.locator("#kronika-title")).to_have_text("Saved in Krönika")
    expect(page.locator("#dr-link")).to_be_hidden()
    targets_back(page)
    expect(page.locator("#next-step")).to_have_text(
        "Next lesson: A timeout and a fallback"
    )
    return page.locator("#kronika-link").get_attribute("href") or ""


def timeout_and_fallback(page: Page, out: Path) -> None:
    """Open, predict, run and read the lesson A timeout and a fallback."""
    page.locator("#next-step").click()
    expect(page.locator("#lesson-title")).to_have_text("A timeout and a fallback")
    expect(page.locator("#lesson-rto")).to_have_text("Shop build 1.5.0")
    page.get_by_label(FALLBACK_ANSWER, exact=True).check()
    page.screenshot(path=str(out / "resilience-fallback.png"))
    run_slow(page, "1.5.0")
    expect(page.locator("#run-status")).to_have_text(
        "completed", timeout=RUN_TIMEOUT_MS
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result")).to_contain_text("Right")
    expect(page.locator("#windows-title")).to_have_text("The p95 of each window")
    if page.locator(".window-bar.over").count() > 1:
        raise AssertionError("more than one window is over the promise")
    page.locator("#windows-panel").screenshot(
        path=str(out / "resilience-fallback-windows.png")
    )
    expect(page.locator("#run-objectives li.pass")).to_have_count(2)
    expect(page.locator("#misses-panel")).to_be_hidden()
    expect(page.locator("#run-checks li.pass")).to_have_count(7)
    expect(page.locator("#run-checks")).to_contain_text("fallback")
    expect(page.locator("#auditor-reading")).to_contain_text("Art. 24(5)")
    targets_back(page)
    page.locator(".system-status").screenshot(
        path=str(out / "resilience-fallback-after.png")
    )
    expect(page.locator("#next-step")).to_have_text("Next lesson: The GameDay")


def gameday(page: Page, out: Path) -> None:
    """Read the run sheet, forecast, run and read The GameDay."""
    page.locator("#next-step").click()
    expect(page.locator("#lesson-title")).to_have_text("The GameDay")
    expect(page.locator("#lesson-load")).to_have_text(
        "4 users for 100 s, shared by 2 runs"
    )
    expect(page.locator("#lesson-slo")).to_have_text("Bar 0.90")
    expect(page.locator("#lesson-steps li")).to_have_count(2)
    expect(page.locator("#lesson-promises li")).to_have_count(3)
    page.screenshot(path=str(out / "resilience-gameday.png"))
    sheet = page.locator("#run-sheet")
    expect(sheet).to_be_visible()
    expect(page.locator(".run-sheet-run")).to_have_count(2)
    expect(sheet).to_contain_text("Blast radius")
    expect(sheet).to_contain_text("fails 3 times in a row")
    expect(page.locator("#run-sheet-roles li")).to_have_count(3)
    expect(page.locator("#run-sheet-trade")).to_contain_text("no run has windows")
    sheet.screenshot(path=str(out / "resilience-gameday-sheet.png"))
    expect(page.locator("#predict-title")).to_have_text("Forecast the failover")
    page.get_by_label(FORECAST, exact=True).check()
    page.locator("#prediction").screenshot(
        path=str(out / "resilience-gameday-forecast.png")
    )
    page.get_by_role("button", name="Run the lesson").click()
    expect(page.locator("#run-status")).to_have_text("running")
    expect(page.locator("#shop-status")).to_contain_text(
        "build 1.5.0 and pays at the payment provider", timeout=120000
    )
    expect(page.locator("#shop-status")).to_contain_text(
        "build 1.0.0 and calls the orders app", timeout=180000
    )
    page.locator(".system-status").screenshot(
        path=str(out / "resilience-gameday-run.png")
    )
    expect(page.locator("#run-status")).to_have_text(
        "completed", timeout=DAY_TIMEOUT_MS
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result")).to_contain_text("Right")
    expect(page.locator("#recovery .metric")).to_have_count(4)
    expect(page.locator("#score-panel")).to_be_visible()
    expect(page.locator("#score-parts li")).to_have_count(4)
    expect(page.locator("#score-words")).to_contain_text("exited 0")
    page.locator("#score-panel").screenshot(
        path=str(out / "resilience-gameday-score.png")
    )
    expect(page.locator("#windows-title")).to_have_text(
        "Failed checkouts in each window of the day"
    )
    expect(page.locator(".window-bar.run-1")).not_to_have_count(0)
    expect(page.locator(".window-bar.run-2")).not_to_have_count(0)
    page.locator("#windows-panel").screenshot(
        path=str(out / "resilience-gameday-windows.png")
    )
    expect(page.locator("#day-runs > li.pass")).to_have_count(2)
    expect(page.locator("#day-runs")).to_contain_text("answered with its fallback")
    expect(page.locator("#day-runs")).to_contain_text("lab-pg-standby:5432")
    expect(page.locator("#day-runs")).to_contain_text("Your forecast")
    page.locator("#runs-panel").screenshot(
        path=str(out / "resilience-gameday-runs.png")
    )
    expect(page.locator("#run-checks li.pass")).to_have_count(17)
    expect(page.locator("#checks-help")).to_contain_text("exit_code")
    page.locator("#checks-panel").screenshot(
        path=str(out / "resilience-gameday-checks.png")
    )
    expect(page.locator("#auditor-reading")).to_contain_text("test programme")
    expect(page.locator("#kronika-title")).to_have_text("Saved in Krönika")
    expect(page.locator("#gameday-link")).to_be_visible()
    expect(page.locator("#kronika-runs a")).to_have_count(2)
    targets_back(page)
    page.locator(".system-status").screenshot(
        path=str(out / "resilience-gameday-after.png")
    )
    expect(page.locator("#next-step")).to_have_text(f"Next lesson: {EVIDENCE}")


def env_value(key: str) -> str:
    """The last value of `key` in the .env of the stack (LAB_ENV_FILE), or ''."""
    lines = Path(os.environ["LAB_ENV_FILE"]).read_text().splitlines()
    values = [line.split("=", 1)[1] for line in lines if line.startswith(key + "=")]
    return values[-1] if values else ""


def as_admin(method: str, path: str, body: dict | None = None) -> tuple[int, dict]:
    """The status and the JSON answer of a request to Krönika as admin."""
    port = env_value("KRONIKA_HOST_HTTP_PORT") or "14318"
    data = None if body is None else json.dumps(body).encode()
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}{path}", data=data, method=method
    )
    request.add_header(
        "Authorization", "Bearer " + env_value("KRONIKA_BOOTSTRAP_TOKEN")
    )
    if data is not None:
        request.add_header("Content-Type", "application/json")
    try:
        with OPENER.open(request, timeout=30) as answer:
            return answer.status, json.loads(answer.read() or b"{}")
    except urllib.error.HTTPError as error:
        return error.code, {}


def sign_in_as_learner(kronika: Page) -> None:
    """Sign in as learner with a one-time password from admin: the form for
    a new password too. Krönika then opens the page the link named."""
    _, users = as_admin("GET", "/api/users")
    learner = next(
        user["id"] for user in users.get("users", []) if user["username"] == "learner"
    )
    password = secrets.token_hex(16)
    status, _ = as_admin(
        "POST", f"/api/users/{learner}/password", {"password": password}
    )
    if status != 200:
        raise AssertionError(f"admin cannot give learner a password ({status})")
    kronika.wait_for_url(re.compile(r"/login\?next="))
    kronika.get_by_label("Username").fill("learner")
    kronika.get_by_label("Password", exact=True).fill(password)
    kronika.get_by_role("button", name="Sign in", exact=True).click()
    expect(kronika.get_by_label("New password", exact=True)).to_be_visible()
    password = secrets.token_hex(16)
    kronika.get_by_label("New password", exact=True).fill(password)
    kronika.get_by_label("Confirm new password").fill(password)
    kronika.get_by_role("button", name="Set new password").click()
    expect(kronika.get_by_role("status")).to_contain_text("Your password is changed")
    kronika.get_by_label("Username").fill("learner")
    kronika.get_by_label("Password", exact=True).fill(password)
    kronika.get_by_role("button", name="Sign in", exact=True).click()


def evidence_questions() -> list[dict]:
    """The questions of Read the evidence, with their answers."""
    return next(item for item in LESSONS if item["title"] == EVIDENCE)["questions"]


def answer(page: Page, question: dict, choice: str) -> None:
    """Choose `choice` in the set of the question."""
    page.locator("fieldset.question", has_text=question["prompt"]).get_by_label(
        choice, exact=True
    ).check()


def drawer_of(kronika: Page, row_id: str):
    """Open the evidence of the row `row_id` of the DORA view: its drawer."""
    row = kronika.get_by_test_id("dora-expectations").locator(
        "tbody tr", has_text=row_id
    )
    row.locator("button.link").click()
    drawer = kronika.get_by_test_id("evidence-drawer")
    expect(drawer.locator("h3.function").first).to_be_visible(timeout=60000)
    return drawer


def read_kronika(kronika: Page, links: list[str], runs: dict, out: Path) -> None:
    """The learner reads the pages of the lesson in Krönika, as its links
    give them, and the runs of Payday failover and of a slow third party."""
    dr_page, experiments, gamedays, dora = links
    kronika.wait_for_url(re.compile(r"/dr\?target=shop"))
    tests = kronika.get_by_role("region", name="DR tests in the period")
    expect(tests).to_contain_text("lab resilience payday failover", timeout=60000)
    expect(tests).to_contain_text("lab resilience gameday payday failover")
    expect(tests).to_contain_text("met")
    expect(tests).not_to_contain_text("slow third party")
    kronika.screenshot(path=str(out / "kronika-evidence-dr.png"), full_page=True)

    kronika.goto(runs["payday"])
    slo = kronika.get_by_test_id("evidence-slos")
    expect(slo).to_contain_text("lab-checkout-availability", timeout=60000)
    expect(kronika.get_by_test_id("rts-verdict")).to_contain_text("would not meet")
    slo.screenshot(path=str(out / "kronika-evidence-slo.png"))

    kronika.goto(experiments)
    expect(
        kronika.get_by_text("lab resilience a slow third party on build 1.0.0").first
    ).to_be_visible(timeout=60000)
    kronika.goto(runs["slow"])
    objectives = kronika.get_by_test_id("evidence-objectives")
    expect(objectives).to_contain_text("p95-at-most-50ms", timeout=60000)
    expect(objectives).to_contain_text("breached")
    objectives.screenshot(path=str(out / "kronika-evidence-p95.png"))

    kronika.goto(gamedays)
    day = kronika.locator("a.row-link", has_text="lab resilience the GameDay").first
    expect(day).to_be_visible(timeout=60000)
    kronika.screenshot(path=str(out / "resilience-gameday-kronika.png"))
    day.click()
    score = kronika.get_by_test_id("gameday-score")
    expect(score).to_contain_text("gold", timeout=60000)
    expect(score).to_contain_text("Held under load")
    kronika.screenshot(path=str(out / "kronika-evidence-gameday.png"), full_page=True)

    kronika.goto(dora)
    expect(kronika.get_by_test_id("dora-header")).to_contain_text(
        "Tumult Learning Lab", timeout=60000
    )
    drawer = drawer_of(kronika, "dora.art11.6.sub2")
    checkout = drawer.locator("section", has=kronika.locator("h3", has_text="lab-0001"))
    expect(checkout).to_contain_text("lab resilience payday failover of the checkout")
    expect(checkout).to_contain_text("lab resilience gameday payday failover")
    drawer.screenshot(path=str(out / "kronika-evidence-switchover.png"))
    drawer.get_by_role("button", name="Close").click()
    drawer = drawer_of(kronika, "rts1774.art9")
    checkout = drawer.locator("section", has=kronika.locator("h3", has_text="lab-0001"))
    slow = checkout.locator(
        "tbody tr", has_text="lab resilience a slow third party on build 1.0.0"
    )
    expect(slow.first).to_contain_text("50 %")
    expect(checkout).not_to_contain_text("payday failover")
    drawer.screenshot(path=str(out / "kronika-evidence-art9.png"))
    drawer.get_by_role("button", name="Close").click()
    scenarios = kronika.get_by_test_id("dora-scenarios")
    for scenario in ("switchover", "third_party_failure", "ict_asset_failure"):
        expect(scenarios.locator(f"tr[data-scenario={scenario}]")).to_contain_text(
            "passed"
        )
    scenarios.screenshot(path=str(out / "kronika-evidence-scenarios.png"))


def read_the_evidence(page: Page, runs: dict, out: Path) -> Page:
    """The fifth lesson: nothing runs; the learner reads Krönika as learner,
    then answers, one wrong first, then each right. The tab of Krönika,
    signed in as learner."""
    page.locator("#next-step").click()
    expect(page.locator("#read-detail")).to_be_visible()
    expect(page.locator("#lesson-detail")).to_be_hidden()
    expect(page.locator("#read-title")).to_have_text(EVIDENCE)
    expect(page.locator(EVIDENCE_CARD)).to_contain_text(
        "Read and answer. Nothing runs."
    )
    links = page.locator("#read-lesson .reading-list a")
    expect(links).to_have_count(len(READING))
    hrefs = [
        links.nth(place).get_attribute("href") or "" for place in range(len(READING))
    ]
    for href, item in zip(hrefs, READING, strict=True):
        if not href.endswith(item["kronika"]):
            raise AssertionError(f"the link {href} is not {item['kronika']}")
    expect(links.nth(3)).to_have_attribute(
        "href", re.compile(rf"/scores\?view=dora&lei={LAB_LEI}$")
    )
    page.locator("#read-detail").screenshot(path=str(out / "resilience-evidence.png"))
    with page.context.expect_page() as opened:
        links.nth(0).click()
    kronika = opened.value
    sign_in_as_learner(kronika)
    read_kronika(kronika, hrefs, runs, out)

    page.bring_to_front()
    questions = evidence_questions()
    wrong_one = questions[1]
    for question in questions:
        wrong = next(c for c in question["choices"] if c != question["answer"])
        answer(page, question, wrong if question is wrong_one else question["answer"])
    lesson = page.locator("#read-lesson")
    page.get_by_role("button", name="Check my answers").click()
    expect(lesson.locator(".answer-summary")).to_have_text(
        f"{len(questions) - 1} of {len(questions)} answers are right. "
        "Change the others, then check again."
    )
    expect(lesson.locator(".question-result.fail")).to_have_count(1)
    expect(page.locator("#read-next")).to_be_hidden()
    page.locator("#read-detail").screenshot(
        path=str(out / "resilience-evidence-answers.png")
    )
    answer(page, wrong_one, wrong_one["answer"])
    page.get_by_role("button", name="Check my answers").click()
    expect(lesson.locator(".answer-summary")).to_have_text(
        "Lesson done. Every answer is right."
    )
    expect(page.locator(EVIDENCE_CARD)).to_contain_text("Done")
    expect(page.locator("#read-next")).to_have_text(f"Next lesson: {BUDGET}")
    page.locator("#read-detail").screenshot(
        path=str(out / "resilience-evidence-done.png")
    )
    return kronika


def budget(page: Page, kronika: Page, out: Path) -> None:
    """From budget to evidence: read the advice, pick the test it allows,
    run it, and find it under Art. 25 of the DORA view."""
    page.locator("#read-next").click()
    expect(page.locator("#lesson-title")).to_have_text(BUDGET)
    expect(page.locator("#lesson-load")).to_have_text(
        "4 users for 30 s, or 1 user for 20 s"
    )
    expect(page.locator("#advice-panel")).to_be_visible()
    expect(page.locator("#advice-tests li")).to_have_count(2)
    expect(page.locator("#predict-title")).to_have_text(
        "Pick the test the advice allows"
    )
    link = page.locator("#slo-link")
    expect(link).to_have_attribute("href", re.compile(rf"/slos/{SLO}$"))
    page.screenshot(path=str(out / "resilience-budget.png"))

    kronika.goto(link.get_attribute("href") or "")
    expect(kronika.get_by_text(SLO).first).to_be_visible(timeout=60000)
    kronika.screenshot(path=str(out / "kronika-budget-slo.png"), full_page=True)

    # The made-up traffic of lab-setup puts the SLO in care: no heavy test.
    page.get_by_label(HEAVY, exact=True).check()
    page.get_by_role("button", name="Run the lesson").click()
    notice = page.locator("#notice")
    expect(notice).to_contain_text("does not allow this test now")
    expect(notice).to_contain_text("Krönika gives the band care")
    # The reason is above the lessons, and the button far below them.
    expect(notice).to_be_in_viewport()
    notice.evaluate("element => element.scrollIntoView({block: 'start'})")
    page.screenshot(path=str(out / "resilience-budget-refused.png"))

    page.get_by_label(SMALL, exact=True).check()
    page.get_by_role("button", name="Run the lesson").click()
    expect(page.locator("#run-status")).to_have_text("running")
    expect(page.locator("#run-advice")).to_contain_text(
        "The test advice when the run started"
    )
    page.locator("#run-panel").screenshot(path=str(out / "resilience-budget-run.png"))
    expect(page.locator("#run-status")).to_have_text(
        "completed", timeout=RUN_TIMEOUT_MS
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result")).to_contain_text("You picked")
    # The small test kept the SLO, so the run alone leaves the budget in room.
    check = page.locator("#slo-check")
    expect(check.locator(".slo-result .tag")).to_have_text("Met")
    advice = check.locator(".slo-advice")
    expect(advice.locator(".tag")).to_have_text("room")
    expect(advice).to_contain_text("Test advice of this run alone: ")
    expect(advice).to_contain_text("chaos and load tests on this SLI are affordable")
    expect(page.locator("#run-checks li.pass")).to_have_count(
        len(BUDGET_LESSON["checks"])
    )
    page.locator("#checks-panel").screenshot(
        path=str(out / "resilience-budget-checks.png")
    )
    expect(page.locator("#auditor-reading")).to_contain_text("Art. 25")
    expect(page.locator("#kronika-title")).to_have_text("Saved in Krönika")
    dora = page.locator("#dora-link")
    expect(dora).to_have_attribute("href", re.compile(rf"lei={LAB_LEI}$"))
    targets_back(page)
    expect(page.locator("#next-step")).to_have_text("Back to all labs")

    kronika.goto(dora.get_attribute("href") or "")
    expect(kronika.get_by_test_id("dora-header")).to_contain_text(
        "Tumult Learning Lab", timeout=60000
    )
    drawer = drawer_of(kronika, "dora.art25.1")
    checkout = drawer.locator("section", has=kronika.locator("h3", has_text="lab-0001"))
    expect(checkout).to_contain_text("lab resilience the small test of the checkout")
    drawer.screenshot(path=str(out / "kronika-budget-art25.png"))


def main() -> None:
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    options: dict = {"headless": True}
    if os.environ.get("PLAYWRIGHT_CHROMIUM_EXECUTABLE"):
        options["executable_path"] = os.environ["PLAYWRIGHT_CHROMIUM_EXECUTABLE"]
    with sync_playwright() as api:
        browser = api.chromium.launch(**options)
        try:
            page = browser.new_page(viewport={"width": 1440, "height": 1000})
            errors: list[str] = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.goto(SHELL)
            page.get_by_role("link", name="Resilience lab").click()
            page.wait_for_url(SHELL + "resilience/")
            expect(page.locator("#engine-status")).to_contain_text("ready")
            targets_back(page)
            expect(page.locator("#reset-panel")).to_be_visible()
            runs = {"payday": payday(page, out)}
            runs["slow"] = slow_third_party(page, out)
            timeout_and_fallback(page, out)
            gameday(page, out)
            kronika = read_the_evidence(page, runs, out)
            budget(page, kronika, out)

            phone = browser.new_page(viewport={"width": 390, "height": 844})
            phone.goto(SHELL + "resilience/")
            expect(phone.locator(".lesson-card")).to_have_count(len(LESSONS))
            expect(phone.locator("#lesson-title")).to_have_text(BUDGET)
            width = phone.evaluate("document.documentElement.scrollWidth")
            if width > 390:
                raise AssertionError(f"the page is {width} px wide on a phone")
            phone.screenshot(path=str(out / "resilience-phone.png"), full_page=True)
            if errors:
                raise AssertionError(f"the page had errors: {errors}")
        finally:
            browser.close()
    print(
        "PASS: a learner predicts, runs and reads Payday failover, the slow "
        "third party and The GameDay, reads the evidence in Krönika, and runs "
        "the test the advice allows, in the browser"
    )


if __name__ == "__main__":
    main()
