"""The browser part of scripts/proof/dr-lab/proof.sh: a learner opens the labs
shell, goes to the DR lab, reads the lesson Back up and restore, predicts,
runs it, reads its RTO and RPO, its promises and its checks, and finds the
links to Krönika and the Reset part. Next lesson opens RTO and RPO in
depth: the learner runs it and reads how Tumult measured the RTO. Next
lesson opens A missed target: the learner runs it and reads the miss and
what an auditor reads. Next lesson opens A planned switchover, then A
failover after a crash: the learner runs each, reads its RTO, its RPO and
the server the orders app writes to after the switch, and sees the pair
put back. Next lesson opens A drill by hand: the learner restores the last
backup with its button, records the drill and submits it; then, in a
browser of its own, the reviewer signs in to Krönika (a new password at
the first sign-in), approves the record and verifies its audit trail.
Back in the lab the record shows verified; the learner signs in to
Krönika, finds the record among the evidence of DORA Art. 12(2) of Tumult
Learning Lab, and answers the questions of the lesson. Next lesson opens
Read it like an auditor: the learner reads the run that missed its target,
plans its fix, reads the DR page, the DORA view and the plans in Krönika
as learner, and answers. Then the page at the width of a phone.

It takes the pictures the how-tos name into OUT: dr-lab.png, dr-steps.png,
dr-predict.png, dr-run.png, dr-numbers.png, dr-checks.png and dr-saved.png
for the first lesson; dr-rto-rpo.png, dr-rto-rpo-steps.png,
dr-rto-rpo-predict.png, dr-rto-rpo-run.png, dr-rto-rpo-timeline.png and
dr-rto-rpo-checks.png for the second; dr-missed.png, dr-missed-predict.png,
dr-missed-run.png, dr-missed-result.png, dr-missed-auditor.png and
dr-missed-saved.png for the third; dr-switchover.png and
dr-failover.png, each with -predict, -run, -numbers, -checks and -after,
for the fourth and the fifth; dr-drill.png, dr-drill-restored.png,
dr-drill-record.png, dr-drill-sign-in.png, dr-drill-approve.png,
dr-drill-verified.png, dr-drill-dora.png and dr-drill-done.png for the
sixth; dr-auditor.png, dr-auditor-missed.png, dr-auditor-planned.png,
dr-auditor-sign-in.png, dr-auditor-dr-page.png, dr-auditor-dora.png,
dr-auditor-plans.png and dr-auditor-done.png for the seventh; and
dr-phone.png. Exits 1 on the first failed expectation. LABS_URL names
another address of the shell. LAB_ENV_FILE names the .env of the stack,
with the passwords of reviewer and learner.

    LAB_ENV_FILE=.env python3 scripts/proof/dr-lab/browser.py OUT
"""

import os
import re
import secrets
import sys
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

from playwright.sync_api import Browser, Page, expect, sync_playwright

# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

SHELL = os.environ.get("LABS_URL", ports.url("LABS_PORT"))
ANSWER = "The orders written after the backup"
RTO_ANSWER = "From the first order that fails to the first order that works again"
MISS_ANSWER = "Deviated: the RPO target is breached"
SWITCH_ANSWER = "None of them"
CRASH_ANSWER = "The orders written while the copy was paused"
LAB_LEI = "TMLT00LEARNLAB000165"
DRILL_ANSWERS = (
    "Another user with the role approver, such as reviewer",
    "Once another person verified the record",
)
AUDITOR_ANSWERS = (
    "Lab orders, lab-0002",
    "The run of A missed target: its RPO is breached",
    "Its origin is manual, and it names reviewer, who verified it",
    "As a failed test, worth half of a test that passed",
    "The run of A missed target failed, and no run of that test passed since",
    "A later run of the same test that passes",
)
# A run of a lesson may take a few minutes.
RUN_TIMEOUT_MS = 300000
# The new password of each user that signed in to Krönika for the first time.
NEW_PASSWORDS: dict[str, str] = {}


def run_next_lesson(
    page: Page,
    title: str,
    answer: str,
    shot: Path,
    steps: bool = True,
    lesson: tuple[int, int, str] = (20, 7, "Notice the loss"),
) -> None:
    """Open the next lesson with its button, predict `answer` and run it
    until the lesson is done. The pictures are `shot` with the part of the
    page after it, such as dr-missed-run.png; `steps` takes one of the
    steps of the lesson too. `lesson` is the RTO target of the lesson, the
    number of its steps and the step that sets it apart."""
    rto, count, step = lesson

    def picture(part: str, where) -> None:
        where.screenshot(path=str(shot.with_name(f"{shot.name}{part}.png")))

    expect(page.locator("#next-step")).to_have_text(f"Next lesson: {title}")
    page.locator("#next-step").click()
    expect(page.locator("#lesson-title")).to_have_text(title)
    expect(page.locator("#lesson-rto")).to_have_text(f"RTO target {rto} s")
    expect(page.locator("#lesson-rpo")).to_have_text("RPO target 10 s")
    expect(page.locator("#lesson-steps li")).to_have_count(count)
    expect(page.locator("#lesson-steps")).to_contain_text(step)
    picture("", page)
    if steps:
        picture("-steps", page.locator("#lesson-detail"))
    page.get_by_label(answer, exact=True).check()
    expect(page.locator("#run-start")).to_be_enabled()
    picture("-predict", page.locator("#prediction"))
    page.get_by_role("button", name="Run the lesson").click()
    expect(page.locator("#run-status")).to_have_text("running")
    picture("-run", page.locator("#run-panel"))
    expect(page.locator("#run-status")).to_have_text(
        "completed", timeout=RUN_TIMEOUT_MS
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result")).to_contain_text("Right")
    # The two reads of the RTO clock, and the step that sets the lesson apart.
    expect(page.locator("#run-timeline li.fail")).to_have_count(1)
    expect(page.locator("#run-timeline li.pass")).to_have_count(1)
    expect(page.locator("#run-timeline")).to_contain_text(step)
    expect(page.locator("#auditor-panel")).to_be_visible()


def rto_rpo(page: Page, out: Path) -> None:
    """The lesson RTO and RPO in depth: the timeline of the run."""
    run_next_lesson(page, "RTO and RPO in depth", RTO_ANSWER, out / "dr-rto-rpo")
    expect(page.locator("#run-description")).to_contain_text("Tumult status: completed")
    expect(page.locator("#misses-panel")).to_be_hidden()
    expect(page.locator("#run-objectives li.pass")).to_have_count(2)
    page.locator("#timeline-panel").screenshot(
        path=str(out / "dr-rto-rpo-timeline.png")
    )
    expect(page.locator("#run-checks li.pass")).to_have_count(6)
    page.locator("#run-panel").screenshot(path=str(out / "dr-rto-rpo-checks.png"))


def missed_target(page: Page, out: Path) -> None:
    """The lesson A missed target: the miss, in plain words, and what an
    auditor reads."""
    run_next_lesson(
        page, "A missed target", MISS_ANSWER, out / "dr-missed", steps=False
    )
    expect(page.locator("#run-description")).to_contain_text("Tumult status: deviated")
    expect(page.locator("#run-objectives li.pass")).to_have_count(1)
    expect(page.locator("#run-objectives li.fail")).to_have_count(1)
    expect(page.locator("#run-misses li")).to_have_count(1)
    expect(page.locator("#run-misses")).to_contain_text("RPO: the run lost")
    page.locator("#run-panel").screenshot(path=str(out / "dr-missed-result.png"))
    expect(page.locator("#auditor-reading")).to_contain_text("Art. 24(5)")
    expect(page.locator("#run-checks li.pass")).to_have_count(5)
    page.locator("#auditor-panel").screenshot(path=str(out / "dr-missed-auditor.png"))
    expect(page.locator("#kronika-title")).to_have_text("Saved in Krönika")
    expect(page.locator("#dr-link")).to_be_visible()
    page.locator("#kronika-panel").screenshot(path=str(out / "dr-missed-saved.png"))


def pair_back(page: Page) -> None:
    """The box Your lab once the lab reset the pair after a run: the primary
    takes writes, the standby streams a copy, and the orders app writes to
    lab-pg-primary. The page reads the pair every 1.5 s."""
    for part, text in (
        ("#primary-status", "The primary takes writes"),
        ("#standby-status", "The standby streams a copy"),
        ("#orders-status", "The orders app writes to lab-pg-primary"),
    ):
        expect(page.locator(part)).to_contain_text(text, timeout=60000)


def switch_lesson(
    page: Page,
    out: Path,
    title: str,
    answer: str,
    name: str,
    lesson: tuple[int, int, str],
) -> None:
    """A lesson that moves the primary role to the standby: the run loses
    no more than its target, the checks name the server the orders app
    writes to after the switch, and the pair is back after the run. The
    pictures are dr-<name>*.png."""
    shot = out / f"dr-{name}"
    run_next_lesson(page, title, answer, shot, steps=False, lesson=lesson)
    expect(page.locator("#run-description")).to_contain_text("Tumult status: completed")
    expect(page.locator("#misses-panel")).to_be_hidden()
    expect(page.locator("#run-objectives li.pass")).to_have_count(2)
    page.locator("#recovery").screenshot(path=str(out / f"dr-{name}-numbers.png"))
    expect(page.locator("#run-checks li.pass")).to_have_count(7)
    expect(page.locator("#run-checks")).to_contain_text("lab-pg-standby:5432")
    page.locator("#checks-panel").screenshot(path=str(out / f"dr-{name}-checks.png"))
    expect(page.locator("#auditor-reading")).to_contain_text("Art. 11(6)")
    pair_back(page)
    page.locator(".system-status").screenshot(path=str(out / f"dr-{name}-after.png"))


def env_value(key: str) -> str:
    """The last value of `key` in the .env of LAB_ENV_FILE."""
    lines = Path(os.environ["LAB_ENV_FILE"]).read_text().splitlines()
    values = [line.split("=", 1)[1] for line in lines if line.startswith(key + "=")]
    if not values:
        raise AssertionError(f"the .env of the stack has no {key}")
    return values[-1]


def sign_in(kronika: Page, user: str, password: str, shot: Path | None = None) -> None:
    """Sign in to Krönika for the first time, as a new user does: the
    password of .env, then a new one, then sign in with it."""
    kronika.wait_for_url(re.compile(r"/login\?next="))
    kronika.get_by_label("Username").fill(user)
    kronika.get_by_label("Password", exact=True).fill(password)
    if shot:
        kronika.screenshot(path=str(shot))
    kronika.get_by_role("button", name="Sign in", exact=True).click()
    expect(kronika.get_by_label("New password", exact=True)).to_be_visible()
    fresh = secrets.token_hex(16)
    kronika.get_by_label("New password", exact=True).fill(fresh)
    kronika.get_by_label("Confirm new password").fill(fresh)
    kronika.get_by_role("button", name="Set new password").click()
    expect(kronika.get_by_role("status")).to_contain_text("Your password is changed")
    NEW_PASSWORDS[user] = fresh
    kronika.get_by_label("Username").fill(user)
    kronika.get_by_label("Password", exact=True).fill(fresh)
    kronika.get_by_role("button", name="Sign in", exact=True).click()


def sign_in_again(kronika: Page, user: str, shot: Path | None = None) -> None:
    """Sign in to Krönika as a user that changed its password before."""
    kronika.wait_for_url(re.compile(r"/login\?next="))
    kronika.get_by_label("Username").fill(user)
    kronika.get_by_label("Password", exact=True).fill(NEW_PASSWORDS[user])
    if shot:
        kronika.screenshot(path=str(shot))
    kronika.get_by_role("button", name="Sign in", exact=True).click()


def review(browser: Browser, link: str, out: Path) -> None:
    """The reviewer, in a browser of its own: signs in to Krönika, approves
    the record and verifies its audit trail."""
    record = parse_qs(urlsplit(link).query)["record"][0]
    reviewer = browser.new_context(viewport={"width": 1440, "height": 1000})
    try:
        kronika = reviewer.new_page()
        kronika.goto(link)
        sign_in(
            kronika,
            "reviewer",
            env_value("LAB_REVIEWER_PASSWORD"),
            out / "dr-drill-sign-in.png",
        )
        kronika.wait_for_url(re.compile(rf"/manual\?tab=queue&record={record}"))
        expect(kronika.get_by_role("heading", name="Sign-off")).to_be_visible()
        kronika.get_by_role("button", name="Approve", exact=True).click()
        expect(
            kronika.get_by_text("Approved. Verified with 1 approval").first
        ).to_be_visible()
        kronika.get_by_role("button", name="Verify audit trail").click()
        expect(kronika.get_by_test_id("audit-verdict")).to_contain_text(
            "Audit trail ok"
        )
        kronika.screenshot(path=str(out / "dr-drill-approve.png"), full_page=True)
    finally:
        reviewer.close()


def counted(browser: Browser, link: str, out: Path) -> None:
    """The learner, in Krönika: the evidence of DORA Art. 12(2) of Tumult
    Learning Lab holds the record of the drill."""
    record = parse_qs(urlsplit(link).query)["record"][0]
    base = f"{urlsplit(link).scheme}://{urlsplit(link).netloc}"
    learner = browser.new_context(viewport={"width": 1440, "height": 1000})
    try:
        kronika = learner.new_page()
        kronika.goto(f"{base}/scores?view=dora&lei={LAB_LEI}")
        sign_in(kronika, "learner", env_value("LAB_LEARNER_PASSWORD"))
        kronika.wait_for_url(re.compile(r"/scores\?view=dora"))
        row = kronika.get_by_test_id("dora-expectations").locator(
            "tr", has_text="Art. 12(2)"
        )
        row.get_by_role("button").first.click()
        drawer = kronika.get_by_test_id("evidence-drawer")
        expect(drawer).to_contain_text(record, timeout=60000)
        expect(drawer).to_contain_text("manual · dr · restore")
        drawer.screenshot(path=str(out / "dr-drill-dora.png"))
    finally:
        learner.close()


def drill(page: Page, browser: Browser, out: Path) -> None:
    """The lesson A drill by hand: restore, record, the reviewer verifies in
    Krönika, the record counts, and the questions."""
    expect(page.locator("#next-step")).to_have_text("Next lesson: A drill by hand")
    page.locator("#next-step").click()
    expect(page.locator("#drill-panel")).to_be_visible()
    expect(page.locator("#drill-title")).to_have_text("A drill by hand")
    expect(page.locator("#drill-restore")).to_be_enabled(timeout=60000)
    page.locator("#drill-panel").screenshot(path=str(out / "dr-drill.png"))
    page.locator("#drill-restore").click()
    expect(page.locator("#drill-restored .metric")).to_have_count(3, timeout=120000)
    expect(page.locator("#drill-counted")).to_contain_text("The backup holds")
    expect(page.locator("#drill-restored")).to_contain_text("planned 30 s: met")
    page.locator("#drill-step-restore").screenshot(
        path=str(out / "dr-drill-restored.png")
    )
    page.locator("#drill-action").fill("Back up the orders database every hour")
    page.locator("#drill-record").click()
    expect(page.locator("#drill-record-status")).to_contain_text("Submitted by learner")
    link = page.locator("#drill-review-link")
    expect(link).to_be_visible()
    page.locator("#drill-panel").screenshot(path=str(out / "dr-drill-record.png"))
    href = link.get_attribute("href") or ""
    review(browser, href, out)
    status = page.locator("#drill-record-status")
    expect(status).to_contain_text("Verified by reviewer", timeout=30000)
    expect(status).to_contain_text("Its seal and audit trail check out")
    expect(status).to_contain_text("The DR page of the orders app lists it")
    expect(page.locator("#drill-auditor-reading")).to_contain_text("Art. 12(2)")
    page.locator("#drill-step-review").screenshot(
        path=str(out / "dr-drill-verified.png")
    )
    counted(browser, href, out)
    for answer in DRILL_ANSWERS:
        page.get_by_label(answer, exact=True).check()
    page.get_by_role("button", name="Check my answers").click()
    expect(page.locator("#drill-questions .answer-summary")).to_contain_text(
        "Lesson done"
    )
    expect(page.locator(".lesson-card[data-lesson=manual-drill]")).to_contain_text(
        "Done"
    )
    page.locator("#drill-step-answer").screenshot(path=str(out / "dr-drill-done.png"))


def read_kronika(browser: Browser, page: Page, out: Path) -> None:
    """The learner, in Krönika, opens the pages of the lesson as its links
    give them: the DR page with the breached run, the drill and the plan,
    the DORA view with Art. 12(2) and Art. 24(5), and the plans."""
    links = page.locator("#plan-questions .reading-list a")
    expect(links).to_have_count(4)
    dr_page, dora, _, plans = (links.nth(n).get_attribute("href") for n in range(4))
    learner = browser.new_context(viewport={"width": 1440, "height": 1000})
    try:
        kronika = learner.new_page()
        kronika.goto(dr_page or "")
        sign_in_again(kronika, "learner", out / "dr-auditor-sign-in.png")
        kronika.wait_for_url(re.compile(r"/dr\?target=dr-orders"))
        register = kronika.get_by_role("region", name="Due register")
        expect(register).to_contain_text("from its plan", timeout=60000)
        tests = kronika.get_by_role("region", name="DR tests in the period")
        expect(tests).to_contain_text("breached")
        expect(tests).to_contain_text("manual restore")
        kronika.screenshot(path=str(out / "dr-auditor-dr-page.png"), full_page=True)

        kronika.goto(dora or "")
        table = kronika.get_by_test_id("dora-expectations")
        expect(table.locator("tr", has_text="Art. 24(5)")).to_contain_text("lab-0002")
        table.locator("tr", has_text="Art. 12(2)").get_by_role("button").first.click()
        drawer = kronika.get_by_test_id("evidence-drawer")
        expect(drawer).to_contain_text("lab dr missed-target", timeout=60000)
        expect(drawer).to_contain_text("50 %")
        drawer.screenshot(path=str(out / "dr-auditor-dora.png"))

        kronika.goto(plans or "")
        expect(
            kronika.get_by_text("lab dr fix: restore the orders database").first
        ).to_be_visible(timeout=60000)
        kronika.screenshot(path=str(out / "dr-auditor-plans.png"), full_page=True)
    finally:
        learner.close()


def auditor(page: Page, browser: Browser, out: Path) -> None:
    """The lesson Read it like an auditor: the run that missed its target,
    the plan of its fix, Krönika as learner, and the questions."""
    expect(page.locator("#drill-next")).to_have_text(
        "Next lesson: Read it like an auditor"
    )
    page.locator("#drill-next").click()
    expect(page.locator("#plan-panel")).to_be_visible()
    expect(page.locator("#plan-title")).to_have_text("Read it like an auditor")
    expect(page.locator(".lesson-card[data-lesson=auditor]")).to_contain_text(
        "Read in Krönika and plan a fix. Nothing runs."
    )
    expect(page.locator("#plan-make")).to_be_enabled(timeout=60000)
    page.screenshot(path=str(out / "dr-auditor.png"))
    expect(page.locator("#plan-missed")).to_contain_text("RPO: the run lost")
    expect(page.locator("#plan-run-link")).to_be_visible()
    page.locator("#plan-step-plan").screenshot(path=str(out / "dr-auditor-missed.png"))
    page.locator("#plan-days").fill("30")
    page.locator("#plan-make").click()
    status = page.locator("#plan-status")
    expect(status).to_contain_text("Planned in Krönika", timeout=30000)
    expect(status).to_contain_text("Owner learner")
    expect(status).to_contain_text(
        "The DR page shows it as the plan that covers the orders app"
    )
    expect(page.locator("#plan-auditor-reading")).to_contain_text("Art. 24(5)")
    expect(page.locator("#plan-link")).to_be_visible()
    page.locator("#plan-step-plan").screenshot(path=str(out / "dr-auditor-planned.png"))
    read_kronika(browser, page, out)
    for answer in AUDITOR_ANSWERS:
        page.get_by_label(answer, exact=True).check()
    page.get_by_role("button", name="Check my answers").click()
    expect(page.locator("#plan-questions .answer-summary")).to_contain_text(
        "Lesson done"
    )
    expect(page.locator(".lesson-card[data-lesson=auditor]")).to_contain_text("Done")
    page.locator("#plan-step-answer").screenshot(path=str(out / "dr-auditor-done.png"))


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
            page.get_by_role("link", name="DR lab").click()
            page.wait_for_url(SHELL + "dr/")
            expect(page.locator("#engine-status")).to_contain_text("ready")
            expect(page.locator("#primary-status")).to_contain_text(
                "The primary takes writes"
            )
            expect(page.locator("#orders-status")).to_contain_text(
                "The orders app writes to lab-pg-primary"
            )
            expect(page.locator("#reset-panel")).to_be_visible()
            expect(page.locator("#lab-reset")).to_be_visible()
            expect(page.locator(".lesson-card")).to_have_count(7)
            expect(page.locator("#lesson-title")).to_have_text("Back up and restore")
            expect(page.locator("#run-start")).to_be_disabled()
            # The page scrolls to its lesson, and Your lab is at its top.
            page.evaluate("window.scrollTo(0, 0)")
            page.screenshot(path=str(out / "dr-lab.png"))

            expect(page.locator("#lesson-steps li")).to_have_count(6)
            expect(page.locator("#lesson-promises li")).to_have_count(2)
            page.locator("#lesson-detail").screenshot(path=str(out / "dr-steps.png"))

            page.get_by_label(ANSWER, exact=True).check()
            expect(page.locator("#run-start")).to_be_enabled()
            page.locator("#prediction").screenshot(path=str(out / "dr-predict.png"))
            page.get_by_role("button", name="Run the lesson").click()
            expect(page.locator("#run-status")).to_have_text("running")
            expect(page.locator("#prediction-result")).to_contain_text(
                f"You predicted: {ANSWER}"
            )
            page.locator("#run-panel").screenshot(path=str(out / "dr-run.png"))
            expect(page.locator("#run-status")).to_have_text(
                "completed", timeout=300000
            )
            expect(page.locator("#verdict-title")).to_have_text("Lesson done")
            expect(page.locator("#prediction-result")).to_contain_text("Right")
            expect(page.locator("#recovery .metric")).to_have_count(2)
            expect(page.locator("#run-objectives li.pass")).to_have_count(2)
            page.locator("#recovery").screenshot(path=str(out / "dr-numbers.png"))
            expect(page.locator("#run-checks li.pass")).to_have_count(6)
            page.locator("#run-panel").screenshot(path=str(out / "dr-checks.png"))
            expect(page.locator("#kronika-title")).to_have_text("Saved in Krönika")
            expect(page.locator("#kronika-link")).to_be_visible()
            expect(page.locator("#dr-link")).to_be_visible()
            page.locator("#kronika-panel").screenshot(path=str(out / "dr-saved.png"))

            # Each lesson opens the next, and the one next step after the
            # last lesson is all labs.
            rto_rpo(page, out)
            missed_target(page, out)
            switch_lesson(
                page,
                out,
                "A planned switchover",
                SWITCH_ANSWER,
                "switchover",
                (30, 5, "Stop the primary"),
            )
            switch_lesson(
                page,
                out,
                "A failover after a crash",
                CRASH_ANSWER,
                "failover",
                (30, 7, "Crash the primary"),
            )
            drill(page, browser, out)
            auditor(page, browser, out)
            expect(page.locator("#plan-next")).to_have_text("Back to all labs")

            phone = browser.new_page(viewport={"width": 390, "height": 844})
            phone.goto(SHELL + "dr/")
            expect(phone.locator(".lesson-card")).to_have_count(7)
            width = phone.evaluate("document.documentElement.scrollWidth")
            if width > 390:
                raise AssertionError(f"the page is {width} px wide on a phone")
            phone.screenshot(path=str(out / "dr-phone.png"), full_page=True)
            if errors:
                raise AssertionError(f"the page had errors: {errors}")
        finally:
            browser.close()
    print(
        "PASS: a learner predicts, runs and reads the five DR lessons, does the "
        "drill by hand that the reviewer verifies, and reads it all like an "
        "auditor, in the browser"
    )


if __name__ == "__main__":
    main()
