"""The browser part of scripts/proof/labs-shell/proof.sh: a learner opens the
labs shell on 127.0.0.1:8088, goes to the chaos lab, runs the first lesson,
reads its journal checks, and stops a second run.

It takes the pictures the how-to names (labs-home.png, labs-chaos.png,
labs-chaos-run.png, labs-chaos-checks.png) into OUT. Exits 1 on the first
failed expectation. LABS_URL names another address of the shell.

    python3 scripts/proof/labs-shell/browser.py OUT
"""

import json
import os
import sys
from pathlib import Path

from playwright.sync_api import expect, sync_playwright

# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

SHELL = os.environ.get("LABS_URL", ports.url("LABS_PORT"))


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
            expect(
                page.get_by_role("heading", name="Start with the tour.")
            ).to_be_visible()
            expect(page.locator("#running")).to_be_hidden()
            page.screenshot(path=str(out / "labs-home.png"))
            page.get_by_role("link", name="Chaos lab").click()
            page.wait_for_url(SHELL + "chaos/")
            expect(page.locator("#engine-status")).to_contain_text("ready")
            expect(page.locator("#target-status")).to_contain_text("responding")
            expect(page.locator(".scenario-card")).to_have_count(4)
            page.screenshot(path=str(out / "labs-chaos.png"))

            page.locator('[data-lesson="latency"]').click()
            page.get_by_label("It breaks while the fault is on.", exact=True).check()
            page.get_by_label("I understand this changes only", exact=False).check()
            page.get_by_role("button", name="Run experiment", exact=True).click()
            expect(page.locator("#run-description")).to_contain_text(
                "running", timeout=20000
            )
            page.screenshot(path=str(out / "labs-chaos-run.png"))
            expect(page.locator("#run-status")).to_have_text("completed", timeout=90000)
            expect(page.locator("#verdict-title")).to_contain_text(
                "deviated", ignore_case=True
            )
            with page.expect_download() as download:
                page.get_by_role("link", name="Export evidence", exact=True).click()
            record = json.loads(Path(download.value.path()).read_text())["run"]
            checks = record["checks"]
            assert checks and all(check["passed"] for check in checks), checks
            rows = page.get_by_role("list", name="Journal checks").get_by_role(
                "listitem"
            )
            expect(rows).to_have_count(len(checks))
            for row, check in zip(rows.all(), checks, strict=True):
                expect(row).to_contain_text("Pass")
                expect(row).to_contain_text(check["fact"])
            with page.expect_download() as download:
                page.get_by_role("link", name="Tumult journal", exact=True).click()
            assert "status: " in Path(download.value.path()).read_text()
            page.locator("#checks-panel").scroll_into_view_if_needed()
            page.screenshot(path=str(out / "labs-chaos-checks.png"))

            page.locator('[data-lesson="db-timeout"]').click()
            page.get_by_label("It breaks while the fault is on.", exact=True).check()
            page.get_by_label("I understand this changes only", exact=False).check()
            page.get_by_role("button", name="Run experiment", exact=True).click()
            expect(page.locator("#run-description")).to_contain_text(
                "running", timeout=20000
            )
            page.get_by_role("button", name="Stop experiment", exact=True).click()
            expect(page.locator("#run-status")).to_have_text("stopped", timeout=30000)

            page.goto(SHELL)
            expect(page.locator("#running")).to_be_hidden()
            assert not errors, errors
            (out / "browser-result.json").write_text(
                json.dumps({"run": record["id"], "checks": checks}, indent=2)
            )
        finally:
            browser.close()


if __name__ == "__main__":
    main()
