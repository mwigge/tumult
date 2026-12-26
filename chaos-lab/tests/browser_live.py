"""Exercise the running Compose lab without an AI key or fabricated responses.

One suite for both ways the chaos lab runs. LAB_URL names the lab: the
standalone lab, such as http://127.0.0.1:8089, or the chaos lab of the demo
stack, http://127.0.0.1:8088/chaos/. In the demo stack each run is saved in
Krönika; alone, the run panel has no Krönika part.
"""

import json
import os
import sys
from pathlib import Path
from urllib.parse import urlsplit

from playwright.sync_api import Page, expect, sync_playwright

ROOT = Path(__file__).parents[1]
OUTPUT = ROOT / "test-results"
KIT = ROOT.parent / "labs" / "kit"
LAB_URL = os.environ.get("LAB_URL", "http://127.0.0.1:8089")
IN_THE_STACK = urlsplit(LAB_URL).path.rstrip("/").endswith("/chaos")
BREAKS = "It breaks while the fault is on."


def journal_facts(path: Path) -> dict[str, object]:
    """The facts of a downloaded journal, read as the lab kit reads them."""
    sys.path.insert(0, str(KIT))
    from labkit.journal import journal_facts as read

    return read(path)


def shown(value: object) -> str:
    """A fact value as the page shows it."""
    if value is None:
        return "none"
    if isinstance(value, list):
        return ", ".join(shown(item) for item in value)
    return json.dumps(value) if isinstance(value, bool) else str(value)


def check_rows_show_the_journal(page: Page, checks: list[dict], journal: Path) -> None:
    """Each lesson check is on the page with its result and the journal value."""
    facts = journal_facts(journal)
    assert [check["seen"] for check in checks] == [
        facts.get(check["fact"]) for check in checks
    ], (checks, facts)
    assert all(check["passed"] for check in checks), checks
    rows = page.get_by_role("list", name="Journal checks").get_by_role("listitem")
    expect(rows).to_have_count(len(checks))
    for row, check in zip(rows.all(), checks, strict=True):
        expect(row).to_contain_text("Pass")
        expect(row).to_contain_text(check["fact"])
        expect(row).to_contain_text(f"Journal: {shown(check['seen'])}")


def start_lesson(page: Page, lesson: str, predicted: str) -> None:
    """Open a lesson, predict, arm the lab and run it."""
    page.locator(f'[data-lesson="{lesson}"]').click()
    start = page.get_by_role("button", name="Run experiment", exact=True)
    expect(start).to_be_disabled()
    page.get_by_label("I understand this changes only", exact=False).check()
    # The run waits for the prediction of the learner.
    expect(start).to_be_disabled()
    page.get_by_label(predicted, exact=True).check()
    start.click()


def card_state(page: Page, lesson: str):
    return page.locator(f'[data-lesson="{lesson}"] .lesson-state')


def main() -> None:
    OUTPUT.mkdir(exist_ok=True)
    with sync_playwright() as browser_api:
        options = {"headless": True}
        executable = os.environ.get("PLAYWRIGHT_CHROMIUM_EXECUTABLE")
        if executable:
            options["executable_path"] = executable
        browser = browser_api.chromium.launch(**options)
        try:
            page = browser.new_page(viewport={"width": 1440, "height": 1000})
            errors = []
            page.on("pageerror", lambda error: errors.append(str(error)))
            page.goto(LAB_URL)
            page.wait_for_load_state("networkidle")
            expect(page.locator("#engine-status")).to_contain_text("ready")
            expect(page.locator("#target-status")).to_contain_text("responding")
            expect(page.locator(".scenario-card")).to_have_count(4)
            expect(page.locator(".scenario-number").first).to_have_text("LESSON 01")
            page.get_by_role("button", name="AI settings").click()
            expect(page.get_by_label("Model", exact=True)).to_have_value("gpt-4.1-mini")
            page.get_by_label("Provider", exact=True).select_option("anthropic")
            expect(page.get_by_label("Model", exact=True)).to_have_value(
                "claude-sonnet-4-6"
            )
            page.get_by_label("API key", exact=True).fill(
                "dummy-browser-secret-never-send"
            )
            page.get_by_role("button", name="Save connection").click()
            expect(page.get_by_role("dialog")).not_to_be_visible()
            page.get_by_role("button", name="AI settings").click()
            expect(page.get_by_label("API key", exact=True)).to_have_value("")
            page.locator("#settings-clear").click()
            expect(page.get_by_role("dialog")).not_to_be_visible()
            page.get_by_role("button", name="AI settings").click()
            page.get_by_label("Provider", exact=True).select_option("ollama")
            expect(page.get_by_label("Model", exact=True)).to_have_value("llama3.2:3b")
            page.get_by_role("button", name="Save connection").click()
            expect(page.get_by_role("dialog")).not_to_be_visible()
            page.get_by_role("button", name="AI settings").click()
            page.locator("#settings-clear").click()
            start_lesson(page, "latency", BREAKS)
            expect(page.locator("#run-status")).to_have_text("completed", timeout=65000)
            expect(page.locator("#verdict-title")).to_contain_text(
                "deviated", ignore_case=True
            )
            # The prediction is next to the result, judged by the journal.
            expect(page.locator("#prediction-said")).to_have_text(
                f"You predicted: {BREAKS}"
            )
            expect(page.locator("#prediction-result")).to_have_text(
                "Right. Tumult measured what you predicted (estimate accuracy 1)."
            )
            exports = {}
            for label in ("Export evidence", "Tumult journal", "Experiment definition"):
                with page.expect_download() as download:
                    page.get_by_role("link", name=label, exact=True).click()
                path = OUTPUT / download.value.suggested_filename
                download.value.save_as(path)
                exports[label] = path
            record = json.loads(exports["Export evidence"].read_text())["run"]
            assert record["baseline"]["healthy"]
            assert record["during"]["p95_ms"] >= 350
            assert record["during"]["errors"] == 0
            assert record["recovery"]["healthy"]
            # Tumult 3 judges the probe of the method, so the fault run deviated.
            assert record["native_status"] == "deviated"
            assert record["estimate"] == {
                "expected_outcome": "deviated",
                "accuracy": 1.0,
            }
            definition = exports["Experiment definition"].read_text()
            assert "steady_state_hypothesis:" in definition
            assert "\nestimate:\n  expected_outcome: deviated\n" in definition
            journal = exports["Tumult journal"].read_text()
            assert "\nstatus: deviated\n" in journal
            assert "\nestimate:\n  expected_outcome: deviated\n" in journal
            assert [check["fact"] for check in record["checks"]] == [
                "status",
                "hypothesis_before",
                "rollbacks",
                "rollback_failures",
            ]
            check_rows_show_the_journal(
                page, record["checks"], exports["Tumult journal"]
            )
            if IN_THE_STACK:
                expect(page.locator("#kronika-title")).to_have_text("Saved in Krönika")
                assert record["kronika"]["saved"] is True, record["kronika"]
            else:
                expect(page.locator("#kronika-panel")).to_be_hidden()
                assert "kronika" not in record
            # The lesson is done: its run passed the checks.
            expect(card_state(page, "latency")).to_have_text("Done")
            page.screenshot(path=str(OUTPUT / "lab-desktop.png"), full_page=True)
            for width in (320, 768, 1024):
                page.set_viewport_size({"width": width, "height": 900})
                assert page.evaluate(
                    "document.documentElement.scrollWidth <= innerWidth"
                )
            page.screenshot(path=str(OUTPUT / "lab-mobile.png"), full_page=True)
            page.set_viewport_size({"width": 1440, "height": 1000})
            start_lesson(page, "db-timeout", BREAKS)
            expect(page.locator("#run-description")).to_contain_text(
                "running", timeout=15000
            )
            page.get_by_role("button", name="Stop experiment", exact=True).click()
            expect(page.locator("#run-status")).to_have_text("stopped", timeout=25000)
            with page.expect_download() as download:
                page.get_by_role("link", name="Export evidence", exact=True).click()
            stopped_file = OUTPUT / download.value.suggested_filename
            download.value.save_as(stopped_file)
            stopped = json.loads(stopped_file.read_text())["run"]
            assert stopped["recovery"]["healthy"]
            assert stopped["verdict"] == "inconclusive"
            assert "checks" not in stopped
            assert stopped["estimate"] == {
                "expected_outcome": "deviated",
                "accuracy": None,
            }
            expect(page.locator("#checks-panel")).to_be_hidden()
            expect(page.locator("#prediction-result")).to_have_text(
                "Not judged. The run ended before Tumult could judge it."
            )
            page.reload()
            page.wait_for_load_state("networkidle")
            expect(page.locator("#provider-status")).to_contain_text("Optional")
            # The progress outlasts a reload: done stays done, a stop is tried.
            expect(card_state(page, "latency")).to_have_text("Done")
            expect(card_state(page, "db-timeout")).to_have_text("Tried")
            assert (
                page.evaluate(
                    "Object.keys(localStorage).length + Object.keys(sessionStorage).length"
                )
                == 0
            )
            assert not errors, errors
            (OUTPUT / "browser-result.json").write_text(
                json.dumps(
                    {
                        "lab_url": LAB_URL,
                        "completed_run": record["id"],
                        "stopped_run": stopped["id"],
                        "baseline_p95_ms": record["baseline"]["p95_ms"],
                        "during_p95_ms": record["during"]["p95_ms"],
                        "recovery_p95_ms": record["recovery"]["p95_ms"],
                        "native_status": record["native_status"],
                        "estimate": record["estimate"],
                        "checks": record["checks"],
                        "browser_errors": errors,
                    },
                    indent=2,
                )
            )
        finally:
            browser.close()


if __name__ == "__main__":
    main()
