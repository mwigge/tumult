"""The browser part of scripts/proof/perf-lab/proof.sh.

`first`: a learner opens the labs shell, goes to the performance lab,
predicts, runs the first lesson, reads its numbers, its promises and its
checks, and goes on to the next lesson. Then the page at the width of a
phone. It takes the pictures the how-tos name (perf-lab.png,
perf-predict.png, perf-run.png, perf-numbers.png, perf-checks.png,
perf-next.png and perf-phone.png) into OUT.

`regression`, once check.py ran the seven lessons that run: the learner
opens the run of the regression lesson from the history and reads the two
builds side by side and the verdict of tumult perf, on a wide screen and on
a phone. It takes perf-regression.png, perf-regression-numbers.png,
perf-regression-verdict.png and perf-regression-phone.png into OUT.

`slo`, after `regression`: the learner opens the SLO lesson, picks a
journey users do not take and is told so, picks the checkout, reads the
candidate SLIs of its baseline with RED and the SLO file of the shop,
predicts, and runs the lesson. The verdict says that the run missed the SLO
of the shop, with the command that checked it, and the test advice of the
run alone says freeze, as its budget is spent. Then the lesson on a phone.
It takes perf-slo.png, perf-slo-journey.png, perf-slo-red.png,
perf-slo-file.png, perf-slo-run.png, perf-slo-check.png and
perf-slo-phone.png into OUT.

`art9`, after `slo`: the learner opens the last lesson, which runs
nothing, follows its link to the DORA view of Tumult Learning Lab in
Krönika, signs in as the user learner, finds the row of RTS 2024/1774
Art. 9, insufficient with a gap for the other two functions, and opens its
evidence: the runs of the shop under Checkout (lab-0001), none under the
other two functions. Back in the lab it answers the questions, one wrong
first, then each right, and the lesson is done. Then the lesson on a
phone. It takes perf-art9.png, kronika-art9-view.png,
kronika-art9-row.png, kronika-art9-panel.png, perf-art9-answers.png,
perf-art9-done.png and perf-art9-phone.png into OUT. To sign in, admin
gives learner a new one-time password with the token of admin in the .env
that LAB_ENV_FILE names.

Exits 1 on the first failed expectation. LABS_URL names another address of
the shell.

    python3 scripts/proof/perf-lab/browser.py OUT [first|regression|slo|art9]
"""

import json
import os
import re
import secrets
import sys
import urllib.error
import urllib.request
from pathlib import Path

from playwright.sync_api import Browser, Page, expect, sync_playwright

# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

SHELL = os.environ.get("LABS_URL", ports.url("LABS_PORT"))
LESSONS = 8
REGRESSION = "Catch a regression between builds"
SLO_LESSON = "Set an SLO and spend its budget"
ART9 = "Read your runs as DORA evidence"
# The journey of the SLO lesson, one users do not take, and the right
# prediction of its run.
JOURNEY = "Buy in the shop: GET /checkout"
NOT_A_JOURNEY = "Ask if the shop is up: GET /health"
SLO_ANSWER = (
    "It misses the SLO: the users past the queue get 503 at once, so many "
    "checkouts fail"
)
# How long a run of the SLO lesson may take, in milliseconds.
SLO_RUN_MS = 240_000
# The test advice of a run that missed the SLO: the events of the run alone
# spent the budget.
FREEZE = (
    "The error budget is spent: inject no fault in this environment and only "
    "verify fixes."
)
LAB_LEI = "TMLT00LEARNLAB000165"
MANIFEST = Path(__file__).resolve().parents[3] / "perf-lab/perflab/lessons.json"
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def first(browser: Browser, page: Page, out: Path) -> None:
    page.goto(SHELL)
    page.get_by_role("link", name="Performance lab").click()
    page.wait_for_url(SHELL + "perf/")
    expect(page.locator("#engine-status")).to_contain_text("ready")
    expect(page.locator("#shop-status")).to_contain_text("Shop on build")
    expect(page.locator("#reset-panel")).to_be_visible()
    expect(page.locator("#lab-reset")).to_be_visible()
    expect(page.locator(".lesson-card")).to_have_count(LESSONS)
    # The one next step: the first lesson open, the others locked.
    expect(page.locator("#lesson-title")).to_have_text("Measure a baseline")
    expect(page.locator('.lesson-card[data-state="locked"]')).to_have_count(LESSONS - 1)
    expect(page.locator("#run-start")).to_be_disabled()
    page.screenshot(path=str(out / "perf-lab.png"))

    page.get_by_label("About 200", exact=True).check()
    expect(page.locator("#run-start")).to_be_enabled()
    page.locator("#lesson-detail").screenshot(path=str(out / "perf-predict.png"))
    page.get_by_role("button", name="Run the lesson").click()
    expect(page.locator("#run-status")).to_have_text("running")
    expect(page.locator("#prediction-result")).to_contain_text(
        "You predicted: About 200"
    )
    page.locator("#run-panel").screenshot(path=str(out / "perf-run.png"))
    expect(page.locator("#run-status")).to_have_text("completed", timeout=120000)
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result")).to_contain_text("Right")
    expect(page.locator(".window-bar")).to_have_count(15)
    expect(page.locator("#run-objectives li.pass")).to_have_count(3)
    # A lesson that compares no builds shows no comparison.
    expect(page.locator("#compare-panel")).to_be_hidden()
    page.locator("#metrics").screenshot(path=str(out / "perf-numbers.png"))
    expect(page.locator("#run-checks li.pass")).to_have_count(5)
    page.locator("#run-panel").screenshot(path=str(out / "perf-checks.png"))

    following = page.locator("#next-step")
    expect(following).to_have_text("Next lesson: Find the slow tail with p99")
    following.click()
    expect(page.locator("#lesson-title")).to_have_text("Find the slow tail with p99")
    expect(page.locator("#lesson-locked")).to_be_hidden()
    # The run of the lesson before goes out of sight.
    expect(page.locator("#run-panel")).to_be_hidden()
    page.screenshot(path=str(out / "perf-next.png"))

    phone = browser.new_page(viewport={"width": 390, "height": 844})
    phone.goto(SHELL + "perf/")
    expect(phone.locator(".lesson-card")).to_have_count(LESSONS)
    narrow(phone)
    phone.screenshot(path=str(out / "perf-phone.png"), full_page=True)


def open_regression_run(page: Page) -> None:
    """Open the newest run of the last lesson from the history."""
    page.goto(SHELL + "perf/")
    expect(page.locator(".lesson-card")).to_have_count(LESSONS)
    # Every lesson that runs is done, so the page opens on the last lesson,
    # which runs nothing. The learner goes back to the regression lesson.
    expect(page.locator("#read-title")).to_have_text(ART9)
    page.locator(".lesson-card", has_text=REGRESSION).click()
    page.locator(".history-item", has_text=REGRESSION).first.click()
    expect(page.locator("#run-title")).to_have_text(REGRESSION)
    expect(page.locator("#run-status")).to_have_text("completed")


def regression(browser: Browser, page: Page, out: Path) -> None:
    open_regression_run(page)
    expect(page.locator("#lesson-title")).to_have_text(REGRESSION)
    expect(page.locator("#read-detail")).to_be_hidden()
    expect(page.locator("#lesson-compare")).to_have_text("Compared with build 1.0.0")
    page.locator("#lesson-detail").screenshot(path=str(out / "perf-regression.png"))
    expect(page.locator("#phase-track li")).to_have_count(4)
    expect(page.locator("#phase-track li").last).to_have_text(
        "Compare the builds (done)"
    )
    expect(page.locator("#run-objectives li.pass")).to_have_count(3)
    page.locator("#objectives-panel").screenshot(
        path=str(out / "perf-regression-numbers.png")
    )
    panel = page.locator("#compare-panel")
    expect(panel).to_be_visible()
    sides = page.locator("#compare-sides .metric")
    expect(sides).to_have_count(2)
    expect(sides.first).to_contain_text("Baseline: build 1.0.0")
    expect(sides.last).to_contain_text("New build: build 1.1.0")
    verdict = page.locator("#compare-verdict")
    expect(verdict.locator(".tag")).to_have_text("Regressed")
    expect(verdict).to_contain_text("Build 1.1.0 is slower than build 1.0.0")
    expect(verdict).to_contain_text("tumult perf exits 3")
    expect(page.locator("#compare-command")).to_have_text(
        "tumult perf shop --env lab --baseline 1.0.0 --candidate 1.1.0 "
        "--min-runs 1 --min-samples 10"
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    panel.screenshot(path=str(out / "perf-regression-verdict.png"))
    expect(page.locator("#next-step")).to_have_text(f"Next lesson: {SLO_LESSON}")

    phone = browser.new_page(viewport={"width": 390, "height": 844})
    open_regression_run(phone)
    expect(phone.locator("#compare-panel")).to_be_visible()
    narrow(phone)
    phone.locator("#compare-panel").screenshot(
        path=str(out / "perf-regression-phone.png")
    )


def open_slo_lesson(page: Page) -> None:
    """Open the SLO lesson from its card."""
    page.goto(SHELL + "perf/")
    expect(page.locator(".lesson-card")).to_have_count(LESSONS)
    # The card of the last lesson names the SLO lesson too, as the one to
    # finish first: pick the card of the lesson itself.
    page.locator('.lesson-card[data-lesson="slo"]').click()
    expect(page.locator("#lesson-title")).to_have_text(SLO_LESSON)
    expect(page.locator("#slo-steps")).to_be_visible()


def slo(browser: Browser, page: Page, out: Path) -> None:
    open_slo_lesson(page)
    page.locator("#lesson-detail").screenshot(path=str(out / "perf-slo.png"))
    steps = page.locator("#slo-steps")
    # A journey users do not take: the lab says so, and the run waits.
    steps.get_by_label(NOT_A_JOURNEY, exact=True).check()
    expect(page.locator("#journey-result .tag")).to_have_text("Not this one")
    page.locator("#prediction").get_by_label(SLO_ANSWER, exact=True).check()
    expect(page.locator("#run-start")).to_be_disabled()
    expect(page.locator("#run-help")).to_have_text(
        "Pick the journey of the SLO first, then predict."
    )
    steps.get_by_label(JOURNEY, exact=True).check()
    expect(page.locator("#journey-result .tag")).to_have_text("Right")
    expect(page.locator("#journey-result")).to_contain_text("Users buy.")
    expect(page.locator("#run-start")).to_be_enabled()
    page.locator("#journey-step").screenshot(path=str(out / "perf-slo-journey.png"))
    # RED on the baseline of the learner: the candidate SLIs.
    cards = page.locator("#red-cards .metric")
    expect(cards).to_have_count(3)
    for place, label in enumerate(("Rate", "Errors", "Duration")):
        expect(cards.nth(place).locator(".metric-label")).to_have_text(label)
    expect(cards.nth(1)).to_contain_text("Availability SLI")
    expect(cards.nth(2)).to_contain_text("at most 100 ms")
    page.locator("#red-cards").screenshot(path=str(out / "perf-slo-red.png"))
    expect(page.locator("#slo-file")).to_have_text(
        "perf-lab/perflab/slos/checkout.slo.yaml"
    )
    expect(page.locator("#slo-text")).to_contain_text("id: lab-checkout-availability")
    expect(page.locator("#slo-text")).to_contain_text("target: 0.995")
    page.locator("#slo-text").screenshot(path=str(out / "perf-slo-file.png"))
    page.locator("#run-start").click()
    expect(page.locator("#run-status")).to_have_text("running")
    expect(page.locator("#slo-check .slo-result .tag")).to_have_text("Wait")
    page.locator("#run-panel").screenshot(path=str(out / "perf-slo-run.png"))
    # The run misses the SLO on purpose; its checks say the lesson is done.
    expect(page.locator("#run-status")).to_have_text("completed", timeout=SLO_RUN_MS)
    line = page.locator("#slo-check")
    expect(line.get_by_role("heading")).to_have_text(
        "The SLO lab-checkout-availability"
    )
    verdict = line.locator(".slo-result")
    expect(verdict.locator(".tag")).to_have_text("Missed")
    expect(verdict).to_contain_text("below the target of 99.5 %")
    advice = line.locator(".slo-advice")
    expect(advice.locator(".tag")).to_have_text("freeze")
    expect(advice).to_have_text(f"freeze Test advice of this run alone: {FREEZE}")
    # The command names the journal as the page of the run saves it.
    expect(line.locator("code")).to_have_text(
        re.compile(
            r"^tumult slo check checkout\.slo\.yaml --journal tumult-[0-9a-f]{32}\.toon\s*$"
        )
    )
    expect(page.locator("#verdict-title")).to_have_text("Lesson done")
    expect(page.locator("#prediction-result .tag")).to_have_text("Right")
    line.screenshot(path=str(out / "perf-slo-check.png"))
    expect(page.locator("#next-step")).to_have_text(f"Next lesson: {ART9}")

    phone = browser.new_page(viewport={"width": 390, "height": 844})
    open_slo_lesson(phone)
    narrow(phone)
    phone.screenshot(path=str(out / "perf-slo-phone.png"), full_page=True)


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


def learner_password() -> str:
    """A new one-time password of the user learner, from admin."""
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
    return password


def sign_in_as_learner(kronika: Page) -> None:
    """Sign in as learner for the first time: the form for a new password
    too. Krönika then opens the page the link named."""
    password = learner_password()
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


def art9_questions() -> list[dict]:
    """The questions of the last lesson, with their answers."""
    lessons = json.loads(MANIFEST.read_text())["lessons"]
    return next(item for item in lessons if item["id"] == "art9")["questions"]


def answer(page: Page, question: dict, choice: str) -> None:
    """Choose `choice` in the set of the question."""
    page.locator("fieldset.question", has_text=question["prompt"]).get_by_label(
        choice, exact=True
    ).check()


def read_the_row(kronika: Page, out: Path) -> None:
    """The DORA view of the lab, the row of Art. 9 and its evidence."""
    kronika.wait_for_url(re.compile(rf"/scores\?view=dora&lei={LAB_LEI}"))
    expect(kronika.get_by_label("Legal entity")).to_have_value(LAB_LEI)
    expect(kronika.get_by_test_id("dora-header")).to_contain_text("Tumult Learning Lab")
    kronika.screenshot(path=str(out / "kronika-art9-view.png"))
    row = kronika.get_by_test_id("dora-expectations").locator(
        "tbody tr", has_text="rts1774.art9"
    )
    expect(row).to_contain_text("RTS 2024/1774 Art. 9")
    expect(row).to_contain_text("house scope")
    # The made-up traffic of lab-setup puts Lab orders and Teaching API in
    # the view. Neither has a load test, so the row reads insufficient with a
    # gap for both, and its evidence still opens the runs of the shop.
    expect(row).to_contain_text("insufficient")
    expect(row).to_contain_text("lab-0002, lab-0003")
    row.screenshot(path=str(out / "kronika-art9-row.png"))
    row.locator("button.link").click()
    drawer = kronika.get_by_test_id("evidence-drawer")
    expect(drawer.get_by_test_id("row-help")).to_contain_text("ran its whole plan")
    expect(drawer).to_contain_text("window 90 days")
    checkout = drawer.locator("section", has=kronika.locator("h3", has_text="lab-0001"))
    # The runs of check.py, one of each lesson, the first run of the baseline
    # from the browser and its run of the SLO lesson: the six that deviated
    # count for half.
    expect(checkout.locator("tbody tr").nth(8)).to_be_visible()
    failed = checkout.locator("tbody tr", has_text="failed")
    expect(failed).to_have_count(6)
    for place in range(6):
        expect(failed.nth(place)).to_contain_text("50 %")
    expect(checkout).to_contain_text("lab perf baseline at 4 users on build 1.0.0")
    # Only Checkout holds the perf runs: no other function of the drawer
    # lists one, and the other two have no record at all.
    others = drawer.locator(
        "section", has_not=kronika.locator("h3", has_text="lab-0001")
    )
    expect(others.locator("tbody tr", has_text="lab perf")).to_have_count(0)
    for function in ("lab-0002", "lab-0003"):
        empty = drawer.locator("section", has=kronika.locator("h3", has_text=function))
        expect(empty).to_contain_text("No record on file for this function.")
    drawer.screenshot(path=str(out / "kronika-art9-panel.png"))


def art9(browser: Browser, page: Page, out: Path) -> None:
    page.goto(SHELL + "perf/")
    expect(page.locator(".lesson-card")).to_have_count(LESSONS)
    # Every lesson that runs is done: the last one is the one next step.
    expect(page.locator("#read-title")).to_have_text(ART9)
    expect(page.locator("#lesson-detail")).to_be_hidden()
    expect(page.locator(".lesson-card", has_text=ART9)).to_contain_text(
        "Read and answer. Nothing runs."
    )
    link = page.get_by_role(
        "link", name="Open the DORA view of Tumult Learning Lab in Krönika"
    )
    expect(link).to_have_attribute(
        "href", re.compile(rf"/scores\?view=dora&lei={LAB_LEI}$")
    )
    page.locator("#read-detail").screenshot(path=str(out / "perf-art9.png"))
    with page.context.expect_page() as opened:
        link.click()
    kronika = opened.value
    sign_in_as_learner(kronika)
    read_the_row(kronika, out)

    page.bring_to_front()
    questions = art9_questions()
    failed = next(item for item in questions if item["id"] == "failed")
    for question in questions:
        wrong = next(c for c in question["choices"] if c != question["answer"])
        answer(page, question, wrong if question is failed else question["answer"])
    lesson = page.locator("#read-lesson")
    page.get_by_role("button", name="Check my answers").click()
    expect(lesson.locator(".answer-summary")).to_have_text(
        f"{len(questions) - 1} of {len(questions)} answers are right. "
        "Change the others, then check again."
    )
    expect(lesson.locator(".question-result.fail")).to_have_count(1)
    expect(page.locator("#read-next")).to_be_hidden()
    page.locator("#read-detail").screenshot(path=str(out / "perf-art9-answers.png"))
    answer(page, failed, failed["answer"])
    page.get_by_role("button", name="Check my answers").click()
    expect(lesson.locator(".answer-summary")).to_have_text(
        "Lesson done. Every answer is right."
    )
    expect(page.locator(".lesson-card", has_text=ART9)).to_contain_text("Done")
    expect(page.locator("#read-next")).to_have_text("Back to all labs")
    page.locator("#read-detail").screenshot(path=str(out / "perf-art9-done.png"))

    phone = browser.new_page(viewport={"width": 390, "height": 844})
    phone.goto(SHELL + "perf/")
    expect(phone.locator("#read-title")).to_have_text(ART9)
    expect(phone.locator("#read-next")).to_have_text("Back to all labs")
    narrow(phone)
    phone.screenshot(path=str(out / "perf-art9-phone.png"), full_page=True)


def narrow(phone: Page) -> None:
    width = phone.evaluate("document.documentElement.scrollWidth")
    if width > 390:
        raise AssertionError(f"the page is {width} px wide on a phone")


STAGES = {"first": first, "regression": regression, "slo": slo, "art9": art9}


def main() -> None:
    out = Path(sys.argv[1])
    stage = sys.argv[2] if len(sys.argv) > 2 else "first"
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
            STAGES[stage](browser, page, out)
            if errors:
                raise AssertionError(f"the page had errors: {errors}")
        finally:
            browser.close()
    print(f"PASS: the {stage} part of the performance lab in the browser")


if __name__ == "__main__":
    main()
