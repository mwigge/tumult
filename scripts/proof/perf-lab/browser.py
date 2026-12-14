"""The browser part of scripts/proof/perf-lab/proof.sh: a learner opens the
labs shell, goes to the performance lab, predicts, runs the first lesson,
reads its numbers, its promises and its checks, and goes on to the next
lesson. Then the page at the width of a phone.

It takes the pictures the how-tos name (perf-lab.png, perf-predict.png,
perf-run.png, perf-numbers.png, perf-checks.png, perf-next.png and
perf-phone.png) into OUT. Exits 1 on the first failed expectation.
LABS_URL names another address of the shell.

    python3 scripts/proof/perf-lab/browser.py OUT
"""

import os
import sys
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

SHELL = os.environ.get("LABS_URL", "http://127.0.0.1:8088/")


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
            page.get_by_role("link", name="Performance lab").click()
            page.wait_for_url(SHELL + "perf/")
            expect(page.locator("#engine-status")).to_contain_text("ready")
            expect(page.locator("#shop-status")).to_contain_text("Shop on build")
            expect(page.locator(".lesson-card")).to_have_count(5)
            # The one next step: the first lesson open, the others locked.
            expect(page.locator("#lesson-title")).to_have_text("Measure a baseline")
            expect(page.locator('.lesson-card[data-state="locked"]')).to_have_count(4)
            expect(page.locator("#run-start")).to_be_disabled()
            page.screenshot(path=str(out / "perf-lab.png"))

            page.get_by_label("About 200", exact=True).check()
            expect(page.locator("#run-start")).to_be_enabled()
            page.locator("#lesson-detail").screenshot(
                path=str(out / "perf-predict.png")
            )
            page.get_by_role("button", name="Run the lesson").click()
            expect(page.locator("#run-status")).to_have_text("running")
            expect(page.locator("#prediction-result")).to_contain_text(
                "You predicted: About 200"
            )
            page.locator("#run-panel").screenshot(path=str(out / "perf-run.png"))
            expect(page.locator("#run-status")).to_have_text(
                "completed", timeout=120000
            )
            expect(page.locator("#verdict-title")).to_have_text("Lesson done")
            expect(page.locator("#prediction-result")).to_contain_text("Right")
            expect(page.locator(".window-bar")).to_have_count(15)
            expect(page.locator("#run-objectives li.pass")).to_have_count(3)
            page.locator("#metrics").screenshot(path=str(out / "perf-numbers.png"))
            expect(page.locator("#run-checks li.pass")).to_have_count(5)
            page.locator("#run-panel").screenshot(path=str(out / "perf-checks.png"))

            following = page.locator("#next-step")
            expect(following).to_have_text("Next lesson: Find the slow tail with p99")
            following.click()
            expect(page.locator("#lesson-title")).to_have_text(
                "Find the slow tail with p99"
            )
            expect(page.locator("#lesson-locked")).to_be_hidden()
            # The run of the lesson before goes out of sight.
            expect(page.locator("#run-panel")).to_be_hidden()
            page.screenshot(path=str(out / "perf-next.png"))

            phone = browser.new_page(viewport={"width": 390, "height": 844})
            phone.goto(SHELL + "perf/")
            expect(phone.locator(".lesson-card")).to_have_count(5)
            width = phone.evaluate("document.documentElement.scrollWidth")
            if width > 390:
                raise AssertionError(f"the page is {width} px wide on a phone")
            phone.screenshot(path=str(out / "perf-phone.png"), full_page=True)
            if errors:
                raise AssertionError(f"the page had errors: {errors}")
        finally:
            browser.close()
    print("PASS: a learner predicts, runs and reads the first lesson in the browser")


if __name__ == "__main__":
    main()
