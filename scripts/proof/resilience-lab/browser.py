"""The browser part of scripts/proof/resilience-lab/proof.sh: a learner opens
the labs shell, goes to the resilience lab, reads the lesson Payday
failover, predicts, runs it, reads the RTO and the RPO, the failed
checkouts of each window, what the outage cost the SLO and the checks, finds
the links to Krönika and sees the shop and the pair put back. Then the page
at the width of a phone.

It takes the pictures the how-to names into OUT: resilience-payday.png,
resilience-payday-predict.png, resilience-payday-run.png,
resilience-payday-windows.png, resilience-payday-slo.png,
resilience-payday-checks.png, resilience-payday-after.png and
resilience-phone.png. Exits 1 on the first failed expectation. LABS_URL
names another address of the shell.

    python3 scripts/proof/resilience-lab/browser.py OUT
"""

import os
import sys
from pathlib import Path

from playwright.sync_api import Page, expect, sync_playwright

SHELL = os.environ.get("LABS_URL", "http://127.0.0.1:8088/")
ANSWER = "A small part, well under 1 %"
# A run of the lesson takes about two minutes, with the resets of the pair.
RUN_TIMEOUT_MS = 400000


def targets_back(page: Page) -> None:
    """The box Your lab once the lab put the targets back after a run. The
    page reads the targets every 1.5 s."""
    for part, text in (
        ("#shop-status", "alone"),
        ("#primary-status", "The primary takes writes"),
        ("#standby-status", "The standby streams a copy"),
        ("#orders-status", "The orders app writes to lab-pg-primary"),
    ):
        expect(page.locator(part)).to_contain_text(text, timeout=90000)


def payday(page: Page, out: Path) -> None:
    """Open, predict, run and read the lesson Payday failover."""
    expect(page.locator(".lesson-card")).to_have_count(1)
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

            phone = browser.new_page(viewport={"width": 390, "height": 844})
            phone.goto(SHELL + "resilience/")
            expect(phone.locator(".lesson-card")).to_have_count(1)
            width = phone.evaluate("document.documentElement.scrollWidth")
            if width > 390:
                raise AssertionError(f"the page is {width} px wide on a phone")
            phone.screenshot(path=str(out / "resilience-phone.png"), full_page=True)
            if errors:
                raise AssertionError(f"the page had errors: {errors}")
        finally:
            browser.close()
    print("PASS: a learner predicts, runs and reads Payday failover in the browser")


if __name__ == "__main__":
    main()
