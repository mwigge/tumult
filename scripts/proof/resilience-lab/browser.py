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
links to the GameDay and its runs, and the targets put back. Then the page
at the width of a phone.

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
resilience-gameday-checks.png, resilience-gameday-after.png and
resilience-phone.png. The picture of the GameDay in Krönika,
resilience-gameday-kronika.png, needs a sign-in to Krönika: the docs
pictures of the release take it. Exits 1 on the first failed expectation.
LABS_URL names another address of the shell.

    python3 scripts/proof/resilience-lab/browser.py OUT
"""

import os
import sys
from pathlib import Path

from playwright.sync_api import Page, expect, sync_playwright

SHELL = os.environ.get("LABS_URL", "http://127.0.0.1:8088/")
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


def payday(page: Page, out: Path) -> None:
    """Open, predict, run and read the lesson Payday failover."""
    expect(page.locator(".lesson-card")).to_have_count(4)
    expect(page.locator("#lesson-title")).to_have_text("Payday failover")
    expect(page.locator("#lesson-load")).to_have_text("4 users for 60 s")
    expect(page.locator("#lesson-rto")).to_have_text("RTO target 30 s")
    expect(page.locator("#lesson-rpo")).to_have_text("RPO target 5 s")
    expect(page.locator("#lesson-slo")).to_have_text("SLO 99.5 % over 30 days")
    expect(page.locator("#lesson-steps li")).to_have_count(6)
    expect(page.locator("#lesson-promises li")).to_have_count(3)
    expect(page.locator("#run-start")).to_be_disabled()
    page.screenshot(path=str(out / "resilience-payday.png"))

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


def slow_third_party(page: Page, out: Path) -> None:
    """Open, predict, run and read the lesson A slow third party."""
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
    expect(page.locator("#run-checks")).to_contain_text("waited")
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
    page.locator("#run-panel").screenshot(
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
    page.locator("#run-panel").screenshot(
        path=str(out / "resilience-gameday-after.png")
    )
    expect(page.locator("#next-step")).to_have_text("Back to all labs")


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
            payday(page, out)
            slow_third_party(page, out)
            timeout_and_fallback(page, out)
            gameday(page, out)

            phone = browser.new_page(viewport={"width": 390, "height": 844})
            phone.goto(SHELL + "resilience/")
            expect(phone.locator(".lesson-card")).to_have_count(4)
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
        "third party and The GameDay in the browser"
    )


if __name__ == "__main__":
    main()
