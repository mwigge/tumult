import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { test } from "node:test";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
// The lab page and the shared lab shell it loads from /kit.
const kit = resolve(root, "..", "labs", "kit", "labkit", "web");
const assets = {
  "index.html": { path: resolve(root, "web", "index.html"), type: "text/html" },
  "guide.html": { path: resolve(root, "web", "guide.html"), type: "text/html" },
  "app.js": { path: resolve(root, "web", "app.js"), type: "text/javascript" },
  "kit/shell.js": { path: resolve(kit, "shell.js"), type: "text/javascript" },
  "kit/shell.css": { path: resolve(kit, "shell.css"), type: "text/css" },
  "kit/reset.js": { path: resolve(kit, "reset.js"), type: "text/javascript" },
  "kit/sign-in.js": {
    path: resolve(kit, "sign-in.js"),
    type: "text/javascript",
  },
};
// What the labs shell says of Reset for a lab, and its answer to a reset.
function resetPlan(lab, calls) {
  return {
    lab,
    calls,
    hard: `make lab-reset LAB=${lab}`,
    help: calls
      ? `Reset sets the target of the lab back to its start. To start the lab again from new, run make lab-reset LAB=${lab} in the clone of Tumult.`
      : `Each lesson rolls its fault back, so there is nothing to reset here. To start the targets of the lab again, run make lab-reset LAB=${lab} in the clone of Tumult.`,
  };
}
// The home page of the labs shell, which lists the labs and links to each.
const shellAssets = {
  "": { path: resolve(kit, "home.html"), type: "text/html" },
  "kit/home.js": { path: resolve(kit, "home.js"), type: "text/javascript" },
  "kit/shell.js": assets["kit/shell.js"],
  "kit/shell.css": assets["kit/shell.css"],
  "kit/sign-in.js": assets["kit/sign-in.js"],
};
const shellLabs = {
  labs: [
    {
      path: "tour/",
      title: "Tour",
      summary: "Run your first experiment through tumult-mcp.",
      start: true,
    },
    {
      path: "chaos/",
      title: "Chaos lab",
      summary: "Turn on one fault and watch what changes.",
      start: false,
    },
  ],
  running: null,
  kronika: "http://localhost:14318",
};
// The Tour lab of the labs image, at /tour/ in the shell.
const tour = resolve(root, "..", "labs", "engine", "tour", "web");
const tourAssets = {
  "": { path: resolve(tour, "index.html"), type: "text/html" },
  "tour.js": { path: resolve(tour, "tour.js"), type: "text/javascript" },
  "kit/shell.js": assets["kit/shell.js"],
  "kit/shell.css": assets["kit/shell.css"],
  "kit/reset.js": assets["kit/reset.js"],
  "kit/sign-in.js": assets["kit/sign-in.js"],
};
const playwright = process.env.PLAYWRIGHT_MODULE || "@playwright/test";
const { chromium } = await import(
  playwright.startsWith("/") ? pathToFileURL(playwright) : playwright
);

async function send(res, asset) {
  if (!asset) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader("Content-Type", asset.type);
  res.end(await readFile(asset.path));
}

test("learner can safely run a lab, review evidence, and configure a read-only tutor", () =>
  learnerRunsALab("/"));

test("learner opens the chaos lab from the labs shell and runs it under its path", () =>
  learnerRunsALab("/chaos/"));

// What the Tour answers once the daemon has the request of a lesson.
function askedFor(validated) {
  return {
    steps: [
      ...validated,
      {
        tool: "tumult_dry_run",
        title: "Dry run",
        ok: true,
        said: "Tier T3. One person with the role admin approves it",
      },
      {
        tool: "tumult_submit_run",
        title: "Ask",
        ok: true,
        said: "The daemon took the request. It waits for a person",
      },
    ],
    request: {
      run_id: "request-1",
      state: "pending_approval",
      waits: true,
      tier: "T3",
      approver_role: "admin",
      asked_by: "demo-tour",
      expires_at_ns: 1800000000000000000,
      url: "http://localhost:14318/runs/request-1",
    },
  };
}

// Where the run of the request stands, as the Tour says it.
function standing(state, said, more = {}) {
  return {
    run_id: "request-1",
    state,
    waits: state === "pending_approval",
    done: false,
    said,
    asked_by: "demo-tour",
    approved_by: null,
    run: null,
    kronika: null,
    ...more,
  };
}

const WAITS = standing(
  "pending_approval",
  "The run waits for a person. No step ran yet.",
);

test("learner takes the tour, a person approves the run, and it opens in Krönika", async () => {
  const calls = [];
  // The lab that holds the one run of the shell, as the tour status says.
  let running = null;
  const lessons = {
    lessons: [
      {
        id: "first-run",
        title: "Run your first experiment",
        summary:
          "Ask Tumult what it can do, check one experiment, then ask for its run.",
        learn: ["Each run is saved in Krönika, the web UI of Tumult."],
        steps: [
          "tumult_discover",
          "tumult_validate",
          "tumult_dry_run",
          "tumult_submit_run",
        ],
        experiments: [
          {
            id: "postgres",
            title: "Kill database connections",
            summary: "Ends every connection to demo-postgres.",
            expect: "completed",
          },
        ],
        links: [],
      },
      {
        id: "analyze",
        title: "Read your run in Krönika",
        summary: "Krönika keeps every run.",
        learn: ["Each run of the tour is in Experiments."],
        steps: [],
        experiments: [],
        links: [
          {
            title: "Experiments",
            summary: "Every run, newest first.",
            url: "http://localhost:14318/experiments",
          },
        ],
      },
    ],
    kronika: "http://localhost:14318",
  };
  const asked = askedFor([
    {
      tool: "tumult_discover",
      title: "Discover",
      ok: true,
      said: "12 plugins, 34 actions",
    },
    {
      tool: "tumult_validate",
      title: "Validate",
      ok: true,
      said: "Valid: 'Demo — PostgreSQL connection kill'",
    },
  ]);
  const ended = standing("passed", "completed in 3.2 seconds", {
    done: true,
    approved_by: "admin",
    run: {
      id: "run-1",
      title: "Demo — PostgreSQL connection kill",
      status: "completed",
      seconds: 3.2,
      expected: "completed",
      as_planned: true,
      slos: [],
    },
    kronika: {
      saved: true,
      url: "http://localhost:14318/experiments/run-1",
      message: "Saved in Krönika.",
    },
  });
  // The answer to the next request, and where its run stands.
  let answer = asked;
  let stands = WAITS;
  // Set to make a look at the run fail with this HTTP status.
  let lookFails = 0;
  const server = createServer(async (req, res) => {
    try {
      const chunks = [];
      for await (const part of req) chunks.push(part);
      const body = chunks.length
        ? JSON.parse(Buffer.concat(chunks))
        : undefined;
      calls.push({ url: req.url, method: req.method, body });
      let value;
      if (req.url === "/api/labs") value = shellLabs;
      else if (req.url === "/tour/api/status")
        value = {
          mcp: { ready: true, role: "operator", reason: null },
          kronika: "http://localhost:14318",
          running,
        };
      else if (req.url === "/tour/api/lessons") value = lessons;
      else if (req.url === "/tour/api/lessons/first-run/runs") value = answer;
      else if (
        req.url ===
        "/tour/api/lessons/first-run/runs/request-1?experiment=postgres"
      ) {
        if (lookFails) res.statusCode = lookFails;
        value = lookFails ? { detail: "no answer of the daemon" } : stands;
      } else if (req.url === "/tour/api/reset") value = resetPlan("tour", 0);
      else if (req.url.startsWith("/tour/")) {
        await send(res, tourAssets[req.url.slice("/tour/".length)]);
        return;
      } else {
        await send(res, shellAssets[req.url.slice(1)]);
        return;
      }
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(value));
    } catch (error) {
      res.writeHead(500).end(String(error));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    const origin = `http://127.0.0.1:${server.address().port}`;
    await page.goto(origin);
    await page.getByRole("link", { name: /Take the tour/ }).click();
    await page.waitForURL(`${origin}/tour/`);
    await page.getByRole("heading", { name: "Take the tour." }).waitFor();
    // The first lesson is open, and runs only once it is armed.
    await page
      .getByRole("heading", { name: "Run your first experiment" })
      .waitFor();
    await page.getByText("✓ tumult-mcp ready").waitFor();
    // The tour has no target to reset: its page names the hard reset, and
    // has no Reset button.
    await page
      .getByText(/nothing to reset here\. .* make lab-reset LAB=tour/)
      .waitFor();
    assert.equal(
      await page.getByRole("button", { name: "Reset the lab" }).count(),
      0,
    );
    const run = page.getByRole("button", {
      name: "Run the lesson",
      exact: true,
    });
    assert.equal(await run.isDisabled(), true);
    // The experiment to run is a small radio button next to its words.
    assert.equal(
      await page
        .getByRole("radio", { name: /Kill database connections/ })
        .evaluate((radio) => radio.getBoundingClientRect().width),
      18,
    );
    await page.getByLabel(/I understand this breaks a part/).check();
    await run.click();
    // The run waits for a person: one line says who, and where.
    await page
      .getByRole("heading", { name: "A person approves this run" })
      .waitFor();
    assert.equal(
      await page.locator("#approval-help").textContent(),
      "Open this link, sign in to Krönika, and approve the run.",
    );
    const request = page.getByRole("link", {
      name: "Open the request in Krönika",
    });
    assert.equal(
      await request.getAttribute("href"),
      "http://localhost:14318/runs/request-1",
    );
    const said = page.locator("#run-said");
    assert.equal(await said.textContent(), WAITS.said);
    // No second request while this one waits.
    await page.getByLabel(/I understand this breaks a part/).check();
    assert.equal(await run.isDisabled(), true);
    // A reload finds the same request again, and asks for nothing new.
    await page.reload();
    await request.waitFor();
    assert.equal(calls.filter((c) => c.method === "POST").length, 1);
    // Another lesson hides it, and its own lesson shows it again.
    await page
      .getByRole("button", { name: /Read your run in Krönika/ })
      .first()
      .click();
    assert.equal(await request.isVisible(), false);
    await page
      .getByRole("button", { name: /Run your first experiment/ })
      .click();
    await request.waitFor();
    // The page follows the run once a person approved it.
    stands = standing("running", "admin approved it. The run goes on now.");
    await said.filter({ hasText: "admin approved it." }).waitFor();
    assert.equal(await request.isVisible(), false);
    stands = ended;
    await page
      .getByRole("heading", { name: "Saved in Krönika", exact: true })
      .waitFor();
    assert.equal(await said.textContent(), "completed in 3.2 seconds");
    assert.deepEqual(calls.find((c) => c.method === "POST").body, {
      experiment: "postgres",
      armed: true,
    });
    // The link names the page of the tour, so Krönika can link back to it.
    assert.equal(
      await page
        .getByRole("link", { name: "Open the run in Krönika" })
        .getAttribute("href"),
      `http://localhost:14318/experiments/run-1?lab=${encodeURIComponent(`${origin}/tour/`)}`,
    );
    assert.equal(
      await page.locator("#kronika-status").textContent(),
      "Krönika keeps this run in the environment demo, under Demo Firm. Open it to read its steps, its journal and its traces.",
    );
    const steps = page
      .getByRole("list", { name: "What happened" })
      .getByRole("listitem");
    assert.deepEqual(await steps.allTextContents(), [
      "Pass Discover · tumult_discover 12 plugins, 34 actions",
      "Pass Validate · tumult_validate Valid: 'Demo — PostgreSQL connection kill'",
      "Pass Dry run · tumult_dry_run Tier T3. One person with the role admin approves it",
      "Pass Ask · tumult_submit_run The daemon took the request. It waits for a person",
    ]);
    for (const width of [320, 390, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
        true,
        `tour overflow at ${width}px`,
      );
    }
    // One next step: the next lesson, which opens Krönika.
    await page
      .getByRole("button", { name: "Next lesson: Read your run in Krönika" })
      .click();
    assert.equal(
      await page
        .getByRole("link", { name: "Open Experiments in Krönika" })
        .getAttribute("href"),
      "http://localhost:14318/experiments",
    );
    await page.getByRole("button", { name: "Back to all labs" }).click();
    await page.waitForURL(`${origin}/`);
    // While the tour asks from another page, Run stays off.
    await page.evaluate(() => window.sessionStorage.clear());
    running = "tour";
    await page.goto(`${origin}/tour/`);
    await page.getByText("✓ tumult-mcp ready").waitFor();
    await page.getByLabel(/I understand this breaks a part/).check();
    assert.equal(await run.isDisabled(), true);
    const help = page.locator("#run-help");
    assert.equal(
      await help.textContent(),
      "The tour asks for a run on another page. Wait a moment.",
    );
    // The page asks again, and Run comes back.
    running = null;
    await help
      .filter({ hasText: "You approve the run in Krönika." })
      .waitFor({ timeout: 10000 });
    assert.equal(await run.isDisabled(), false);
    // A person says no: the page says so, and Run is free again.
    stands = standing("rejected", "admin said no: not today. No step ran.", {
      done: true,
    });
    await run.click();
    await said.filter({ hasText: "admin said no: not today." }).waitFor();
    assert.equal(await request.isVisible(), false);
    assert.equal(await page.locator("#kronika-panel").isVisible(), false);
    await page.getByLabel(/I understand this breaks a part/).check();
    assert.equal(await run.isDisabled(), false);
    // The learner may leave a request to Krönika and ask for another run.
    stands = WAITS;
    await run.click();
    await page.getByRole("button", { name: "Ask for another run" }).click();
    assert.equal(await page.locator("#result-panel").isVisible(), false);
    await page.getByLabel(/I understand this breaks a part/).check();
    assert.equal(await run.isDisabled(), false);
    const again = page.getByRole("button", { name: "Look again" });
    const leave = page.getByRole("button", { name: "Ask for another run" });
    // The rollback failed: a warning, no success, and a way on.
    stands = standing(
      "rollback_pending",
      "The rollback of the run failed, so the fault may still be active.",
      {
        done: true,
        run: { ...ended.run, as_planned: false, rollback_failed: true },
      },
    );
    await run.click();
    await said.filter({ hasText: "may still be active" }).waitFor();
    assert.equal(
      await page.locator("#run-verdict").textContent(),
      "The run did not go as planned: its journal says completed, and its rollback failed.",
    );
    assert.equal(await leave.isVisible(), true);
    assert.equal(await again.isVisible(), false);
    const settle = page.getByRole("link", {
      name: "Open the failed rollback in Krönika",
    });
    assert.equal(
      await settle.getAttribute("href"),
      "http://localhost:14318/runs/request-1",
    );
    // The daemon forgot the run: the page stops, and Run is free.
    stands = WAITS;
    await page.getByLabel(/I understand this breaks a part/).check();
    await run.click();
    await request.waitFor();
    assert.equal(await settle.isVisible(), false);
    lookFails = 404;
    await page
      .locator("#result-panel")
      .waitFor({ state: "hidden", timeout: 10000 });
    lookFails = 0;
    await page.getByLabel(/I understand this breaks a part/).check();
    assert.equal(await run.isDisabled(), false);
    // Errors that repeat, and a run that never changes: the page looks less
    // often, then stops with a message and offers both ways on.
    const looksAt = () => calls.filter((c) => c.url.includes("runs/request-1"));
    await page.clock.install();
    await page.evaluate(() => {
      const send = window.fetch;
      window.lookedAt = [];
      window.fetch = (url, ...more) => {
        if (String(url).includes("runs/request-1"))
          window.lookedAt.push(Date.now());
        return send(url, ...more);
      };
    });
    const lookedAt = () => page.evaluate(() => window.lookedAt);
    // Let `seconds` pass on the page, one at a time, so each look is seen.
    const pass = async (seconds) => {
      for (let second = 0; second < seconds; second += 1) {
        await page.clock.runFor(1000);
        await page.waitForTimeout(10);
      }
    };
    const waits = async () => {
      const times = await lookedAt();
      return times.slice(1).map((time, look) => (time - times[look]) / 1000);
    };
    await run.click();
    await request.waitFor();
    await pass(240);
    const waited = await waits();
    assert.ok(waited[0] <= 4, `the first waits: ${waited}`);
    assert.ok(waited.length < 20, `it slows down: ${waited}`);
    assert.ok(waited.at(-1) >= 28, `up to 30 seconds: ${waited}`);
    assert.ok(waited.at(-1) <= 34, `and no longer: ${waited}`);
    // Back on the tab: it looks at once, and often again. A tab that is
    // left asks for nothing.
    const tab = (hidden) =>
      page.evaluate((value) => {
        Object.defineProperty(document, "hidden", {
          configurable: true,
          value,
        });
        document.dispatchEvent(new window.Event("visibilitychange"));
      }, hidden);
    const looked = (await lookedAt()).length;
    await tab(true);
    await page.waitForTimeout(50);
    assert.equal((await lookedAt()).length, looked);
    await tab(false);
    await page.waitForFunction((n) => window.lookedAt.length > n, looked, {
      polling: 20,
    });
    await pass(5);
    const back = (await waits()).slice(looked);
    assert.ok(back.length > 0 && back[0] <= 4, `often again: ${back}`);
    await leave.click();
    for (const [fails, message] of [
      [502, /no answer several times and stopped looking/],
      [0, /Nothing changed for 30 minutes, so the tour stopped looking/],
    ]) {
      lookFails = 0;
      await page.getByLabel(/I understand this breaks a part/).check();
      await run.click();
      await request.waitFor();
      lookFails = fails;
      const before = looksAt().length;
      for (let step = 0; step < 80 && !(await again.isVisible()); step += 1) {
        await page.clock.runFor(30000);
        await page.waitForTimeout(20);
      }
      await page.locator("#notice").filter({ hasText: message }).waitFor();
      const made = looksAt().length - before;
      await page.clock.runFor(3600000);
      assert.equal(looksAt().length - before, made, "it looks no more");
      assert.equal(await leave.isVisible(), true);
      // Look again follows the run once more.
      lookFails = 0;
      await again.click();
      await again.waitFor({ state: "hidden" });
      await leave.click();
    }
    await page.getByLabel(/I understand this breaks a part/).check();
    // The daemon refuses the plan: the call says why, and nothing waits.
    answer = {
      steps: [
        {
          tool: "tumult_dry_run",
          title: "Dry run",
          ok: false,
          said: "The daemon refuses this run: the target x is not listed",
        },
      ],
      request: null,
    };
    await run.click();
    await steps.filter({ hasText: "the target x is not listed" }).waitFor();
    assert.equal(await request.isVisible(), false);
    assert.equal(
      await page.locator("#run-status").textContent(),
      "not asked for",
    );
    assert.deepEqual(errors, []);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});

test("learner reads the test advice, runs the SLO lesson and follows the run to DORA", async () => {
  const care = "24 % of the error budget is left, under 50 %: test with care.";
  const protect =
    "6 % of the error budget is left, under 20 %: run only safe tests.";
  const slo = "http://localhost:14318/slos/api-worker-jobs-availability";
  const dora =
    "http://localhost:14318/scores?view=dora&lei=529900T8BM49AURSDO55";
  const lessons = {
    lessons: [
      {
        id: "slo-to-dora",
        title: "From SLO to DORA",
        summary: "Read the error budget of two SLOs, then test one.",
        learn: ["The run keeps the band at its start."],
        steps: ["tumult_validate", "tumult_dry_run", "tumult_submit_run"],
        advice: ["api-worker-jobs-availability", "api-worker-jobs-latency"],
        why: "So you test availability now, and latency once its budget recovers.",
        experiments: [
          {
            id: "jobs-slo",
            title: "Freeze the job worker for 3 seconds",
            summary:
              "Freezes api-worker while its probe reads the jobs it accepts.",
            expect: "completed",
          },
        ],
        links: [
          {
            title: "the page of the SLO",
            summary: "Its page lists the run.",
            url: slo,
          },
          { title: "DORA", summary: "Art. 25(1) lists the run.", url: dora },
        ],
      },
    ],
    kronika: "http://localhost:14318",
  };
  // Krönika gives the advice once the seed is done; before, it says why not.
  let advice = { advice: [], reason: "This stack has no Krönika." };
  const asked = askedFor([
    { tool: "tumult_validate", title: "Validate", ok: true, said: "Valid." },
  ]);
  const ended = standing("passed", "completed in 8.0 seconds", {
    done: true,
    run: {
      id: "run-slo",
      title: "api-worker jobs SLO",
      status: "completed",
      seconds: 8,
      expected: "completed",
      as_planned: true,
      slos: [
        {
          id: "api-worker-jobs-availability",
          band_at_start: "care",
          budget_burned: 0.0002,
          bad_events: 2,
        },
      ],
    },
    kronika: {
      saved: true,
      url: "http://localhost:14318/experiments/run-slo",
      message: "Saved in Krönika.",
    },
  });
  const server = createServer(async (req, res) => {
    try {
      let value;
      if (req.url === "/api/labs") value = shellLabs;
      else if (req.url === "/tour/api/status")
        value = {
          mcp: { ready: true, role: "operator", reason: null },
          kronika: "http://localhost:14318",
          running: null,
        };
      else if (req.url === "/tour/api/lessons") value = lessons;
      else if (req.url === "/tour/api/lessons/slo-to-dora/advice")
        value = advice;
      else if (req.url === "/tour/api/lessons/slo-to-dora/runs") value = asked;
      else if (req.url.startsWith("/tour/api/lessons/slo-to-dora/runs/"))
        value = ended;
      else if (req.url === "/tour/api/reset") value = resetPlan("tour", 0);
      else if (req.url.startsWith("/tour/")) {
        await send(res, tourAssets[req.url.slice("/tour/".length)]);
        return;
      } else {
        await send(res, shellAssets[req.url.slice(1)]);
        return;
      }
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(value));
    } catch (error) {
      res.writeHead(500).end(String(error));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    const origin = `http://127.0.0.1:${server.address().port}`;
    await page.goto(`${origin}/tour/`);
    await page.getByRole("heading", { name: "From SLO to DORA" }).waitFor();
    // With no advice, the page says why and what to do.
    const items = page.locator("#lesson-advice li");
    await items.filter({ hasText: "This stack has no Krönika." }).waitFor();
    // With the advice: the band as a word, the reason, what to do, the page.
    advice = {
      advice: [
        {
          id: "api-worker-jobs-availability",
          name: "Jobs are accepted",
          band: "care",
          reason: care,
          decision: "Test it now, with care: a small fault, off peak.",
          url: slo,
        },
        {
          id: "api-worker-jobs-latency",
          name: "Jobs are accepted within 300 ms",
          band: "protect",
          reason: protect,
          decision:
            "Leave it alone now: run only safe tests until its budget recovers.",
          url: "http://localhost:14318/slos/api-worker-jobs-latency",
        },
      ],
      reason: null,
    };
    await page.reload();
    await items
      .filter({ hasText: "Jobs are accepted within 300 ms" })
      .waitFor();
    assert.deepEqual(await items.allTextContents(), [
      `careJobs are accepted${care} Test it now, with care: a small fault, off peak.Open the SLO in Krönika`,
      `protectJobs are accepted within 300 ms${protect} Leave it alone now: run only safe tests until its budget recovers.Open the SLO in Krönika`,
    ]);
    assert.deepEqual(
      await items.evaluateAll((lines) => lines.map((line) => line.className)),
      ["pass", "fail"],
    );
    assert.equal(
      await page.locator("#lesson-why").textContent(),
      "So you test availability now, and latency once its budget recovers.",
    );
    await page.getByLabel(/I understand this breaks a part/).check();
    await page
      .getByRole("button", { name: "Run the lesson", exact: true })
      .click();
    await page
      .getByRole("heading", { name: "Saved in Krönika", exact: true })
      .waitFor();
    // What the run cost the SLO, with the band at its start.
    assert.deepEqual(
      await page
        .getByRole("list", { name: "What the run cost each SLO" })
        .getByRole("listitem")
        .allTextContents(),
      [
        "careapi-worker-jobs-availabilityBand at start: care. Bad events: 2. Budget burned: 0.02 %.",
      ],
    );
    // One next step from the run: the page of the SLO, then DORA.
    const follow = page.locator("#result-links a");
    assert.deepEqual(
      await follow.evaluateAll((links) => links.map((link) => link.href)),
      [slo, dora],
    );
    for (const width of [320, 390, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
        true,
        `SLO lesson overflow at ${width}px`,
      );
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});

// A lesson of the chaos lab as `api/lessons` gives it.
function chaosLesson(id, order, title, state) {
  return {
    id,
    order,
    kind: "run",
    title,
    description: `What ${title} does.`,
    teaches: `What ${title} teaches.`,
    requires: [],
    state,
    locked: null,
    phases: [
      { id: "baseline", title: "Baseline" },
      { id: "during", title: "Fault active" },
      { id: "recovery", title: "Recovery" },
    ],
    parameters: {},
    timeout_s: 45,
  };
}

test("learner reads whether the prediction was right next to the result", async () => {
  const finished = (id, estimate) => ({
    id,
    scenario_id: "latency",
    title: "Slow responses",
    status: "completed",
    phase: "complete",
    started_at: "2026-12-13T08:00:00Z",
    finished_at: "2026-12-13T08:00:20Z",
    events: [],
    baseline: null,
    during: null,
    recovery: null,
    journal_available: true,
    verdict: "deviated",
    explanation: "The measured fault window broke the objective.",
    estimate,
  });
  const runs = [
    finished("run-right", { expected_outcome: "deviated", accuracy: 1 }),
    finished("run-wrong", { expected_outcome: "unaffected", accuracy: 0 }),
    finished("run-none", null),
  ];
  const scenario = (id, title) => ({
    id,
    title,
    description: `What ${title} does.`,
    hypothesis: "All responses succeed and p95 stays at or below 200 ms.",
    learning: `What ${title} teaches.`,
    fault: id,
    target: "Isolated teaching API",
    duration_s: 12,
    threshold_ms: 200,
  });
  const server = createServer(async (req, res) => {
    try {
      let value;
      if (req.url === "/api/status")
        value = {
          engine: { available: true, version: "tumult 3.0.10" },
          target: { healthy: true },
          provider: { configured: false },
          mode: "local-lab",
          active_run_id: null,
        };
      else if (req.url === "/api/lessons")
        value = {
          lab: "chaos",
          lessons: [
            chaosLesson("latency", 1, "Slow responses", "done"),
            chaosLesson("http-errors", 2, "HTTP failures", "new"),
          ],
        };
      else if (req.url === "/api/scenarios")
        value = [
          scenario("latency", "Slow responses"),
          scenario("http-errors", "HTTP failures"),
        ];
      else if (req.url === "/api/runs") value = runs;
      else if (req.url.startsWith("/api/runs/"))
        value = runs.find((run) => req.url === `/api/runs/${run.id}`);
      else {
        await send(
          res,
          assets[req.url === "/" ? "index.html" : req.url.slice(1)],
        );
        return;
      }
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(value));
    } catch (error) {
      res.writeHead(500).end(String(error));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await page.locator('[data-lesson="http-errors"]').waitFor();
    assert.deepEqual(await page.locator(".lesson-state").allTextContents(), [
      "Done",
      "Not started",
    ]);
    assert.deepEqual(await page.locator(".scenario-number").allTextContents(), [
      "LESSON 01",
      "LESSON 02",
    ]);
    const open = async (index) => {
      await page.locator(".history-item").nth(index).click();
      await page.locator("#run-panel").waitFor();
    };
    await open(0);
    await page.locator("#prediction-said", { hasText: "It breaks" }).waitFor();
    assert.equal(
      await page.locator("#prediction-said").textContent(),
      "You predicted: It breaks while the fault is on.",
    );
    assert.equal(
      await page.locator("#prediction-result").textContent(),
      "Right. Tumult measured what you predicted (estimate accuracy 1).",
    );
    // The run passed, so the one next step is the next lesson.
    assert.equal(
      await page.locator("#next-step").textContent(),
      "Next lesson: HTTP failures",
    );
    await page.locator("#next-step").click();
    assert.equal(
      await page.locator("#selected-title").textContent(),
      "HTTP failures",
    );
    await open(1);
    await page.locator("#prediction-said", { hasText: "It holds" }).waitFor();
    assert.equal(
      await page.locator("#prediction-said").textContent(),
      "You predicted: It holds: every request succeeds within 200 ms.",
    );
    assert.equal(
      await page.locator("#prediction-result").textContent(),
      "Not this time. Tumult measured another outcome (estimate accuracy 0). Compare the fault window with your prediction.",
    );
    // A run with no prediction shows no prediction.
    await open(2);
    await page.locator("#prediction-panel").waitFor({ state: "hidden" });
    for (const width of [320, 390, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
        true,
        `prediction overflow at ${width}px`,
      );
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});

test("learner reads what to do when Tumult or the sandbox is not ready", async () => {
  const server = createServer(async (req, res) => {
    try {
      let value;
      if (req.url === "/api/status")
        value = {
          engine: { available: false, version: null },
          target: { healthy: false },
          provider: { configured: false },
          mode: "local-lab",
          active_run_id: null,
        };
      else if (req.url === "/api/lessons")
        value = { lab: "chaos", lessons: [] };
      else if (req.url === "/api/scenarios" || req.url === "/api/runs")
        value = [];
      else {
        await send(
          res,
          assets[req.url === "/" ? "index.html" : req.url.slice(1)],
        );
        return;
      }
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(value));
    } catch (error) {
      res.writeHead(500).end(String(error));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await page.locator("#engine-status", { hasText: "⚠" }).waitFor();
    assert.equal(
      await page.locator("#engine-status").textContent(),
      "⚠ Tumult is not ready. Reload this page in a minute. If it stays, run make lab-reset LAB=chaos.",
    );
    assert.equal(
      await page.locator("#target-status").textContent(),
      "⚠ The sandbox is not ready. Reload this page in a minute. If it stays, run make lab-reset LAB=chaos.",
    );
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});

// The page of a lab that draws its lessons with the kit shell: the lesson
// cards from `api/lessons`, and a lesson with no run when one is chosen.
const lessonsPage = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Lessons</title>
<link rel="stylesheet" href="kit/shell.css"></head>
<body><main>
<p id="notice" class="notice" hidden></p>
<div id="lessons" class="scenario-list"></div>
<section id="lesson" class="panel"></section>
</main>
<script type="module">
import { $, api, notice, renderLessons, renderReadLesson } from "./kit/shell.js";
const state = { lessons: [], selected: null };
function list() {
  renderLessons($("lessons"), state.lessons, {
    selected: state.selected,
    onSelect: choose,
  });
}
function choose(lesson) {
  state.selected = lesson.id;
  list();
  if (lesson.kind === "read")
    renderReadLesson($("lesson"), lesson, { onAnswered: load });
}
async function load() {
  try {
    state.lessons = (await api("/lessons")).lessons;
    list();
  } catch (error) {
    notice(error.message);
  }
}
load();
</script>
</body></html>`;

test("learner sees what each lesson needs first and answers a lesson with no run", async () => {
  const posted = [];
  const lesson = (id, order, kind, title, state, locked = null) => ({
    id,
    order,
    kind,
    title,
    description: `What ${title} does.`,
    teaches: `What ${title} teaches.`,
    requires: [],
    state,
    locked,
  });
  const reading = [
    {
      title: "DR register",
      summary: "Every DR run and record, by target.",
      page: "/dr",
      url: "http://localhost:14318/dr",
    },
    {
      title: "Run sheet",
      summary: "The plan of the day and its roles.",
      page: null,
      url: null,
    },
  ];
  const questions = [
    {
      id: "counts",
      prompt: "Which run counts for the restore row?",
      choices: ["Any run of the day", "A run with a restore step"],
    },
    {
      id: "where",
      prompt: "Where does an auditor find your run?",
      choices: ["In Krönika", "In the lab only"],
    },
  ];
  const restoreFirst = 'Finish the lesson "Restore after data loss" first.';
  const lessons = () => [
    lesson("backup", 1, "run", "Back up, then prove it", "done"),
    lesson("restore", 2, "run", "Restore after data loss", "tried"),
    {
      ...lesson("auditor", 3, "read", "Read it like an auditor", "new"),
      reading,
      questions,
    },
    lesson(
      "failover",
      4,
      "run",
      "Failover after a crash",
      "locked",
      restoreFirst,
    ),
    {
      ...lesson(
        "evidence",
        5,
        "read",
        "Read the evidence",
        "locked",
        restoreFirst,
      ),
      reading: [reading[1]],
      questions: [questions[0]],
    },
  ];
  let answered = false;
  const result = (right) => ({
    lesson: "auditor",
    done: right,
    questions: [
      {
        id: "counts",
        right,
        explain: right
          ? "The row reads the restore step of the run."
          : "Look again at what you read, then choose again.",
      },
      {
        id: "where",
        right: true,
        explain: "Each lab run lands in Krönika, in the environment lab.",
      },
    ],
  });
  const server = createServer(async (req, res) => {
    try {
      const chunks = [];
      for await (const part of req) chunks.push(part);
      let value;
      if (req.url === "/") {
        res.setHeader("Content-Type", "text/html");
        res.end(lessonsPage);
        return;
      } else if (req.url === "/api/lessons") {
        value = { lab: "dr", lessons: lessons() };
        if (answered) value.lessons[2].state = "done";
      } else if (req.url === "/api/lessons/auditor/answers") {
        const body = JSON.parse(Buffer.concat(chunks));
        posted.push(body);
        answered = body.answers.counts === 1;
        value = result(answered);
      } else {
        await send(res, assets[req.url.slice(1)]);
        return;
      }
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(value));
    } catch (error) {
      res.writeHead(500).end(String(error));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    const card = (id) => page.locator(`[data-lesson="${id}"]`);
    await card("failover").waitFor();
    // Each card says how far the learner got, and a locked one what to do first.
    assert.deepEqual(await page.locator(".lesson-state").allTextContents(), [
      "Done",
      "Tried",
      "Not started",
      "Locked",
      "Locked",
    ]);
    assert.equal(
      await card("failover").locator(".lesson-needs").textContent(),
      restoreFirst,
    );
    assert.equal(await card("backup").locator(".lesson-needs").count(), 0);
    assert.equal(
      await card("auditor").locator(".lesson-kind").textContent(),
      "Read and answer. Nothing runs.",
    );
    assert.equal(await card("restore").locator(".lesson-kind").count(), 0);
    // A lesson with no run: what to read, then its questions.
    await card("auditor").click();
    assert.equal(await card("auditor").getAttribute("aria-pressed"), "true");
    assert.equal(
      await page
        .getByRole("link", { name: "Open DR register in Krönika" })
        .getAttribute("href"),
      "http://localhost:14318/dr",
    );
    await page.getByText("Run sheet").waitFor();
    const check = page.getByRole("button", { name: "Check my answers" });
    await page
      .getByRole("group", { name: "Which run counts for the restore row?" })
      .getByLabel("Any run of the day")
      .check();
    await page
      .getByRole("group", { name: "Where does an auditor find your run?" })
      .getByLabel("In Krönika")
      .check();
    await check.click();
    await page
      .getByText(
        "1 of 2 answers are right. Change the others, then check again.",
      )
      .waitFor();
    assert.deepEqual(posted, [{ answers: { counts: 0, where: 0 } }]);
    assert.equal(
      await page.locator(".question-result").first().textContent(),
      "Not yet Look again at what you read, then choose again.",
    );
    await page.getByLabel("A run with a restore step").check();
    await check.click();
    await page.getByText("Lesson done. Every answer is right.").waitFor();
    assert.equal(
      await page.locator(".question-result").first().textContent(),
      "Right The row reads the restore step of the run.",
    );
    // The card of the lesson reads done once the lab says so.
    await card("auditor").locator(".lesson-state.done").waitFor();
    // A locked lesson with no run takes no answers and says what to do first.
    await card("evidence").click();
    assert.equal(await check.isDisabled(), true);
    await page.locator(".answer-summary", { hasText: restoreFirst }).waitFor();
    assert.equal(posted.length, 2);
    for (const width of [320, 390, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
        true,
        `lessons overflow at ${width}px`,
      );
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});

// The lab answers under `base`: `/` alone, or `/chaos/` in the labs shell,
// which then serves its home page at `/`.
async function learnerRunsALab(base) {
  const calls = [];
  let history = [];
  const run = {
    id: "run-1",
    scenario_id: "latency",
    title: "Slow dependency",
    status: "running",
    phase: "during",
    events: [
      { at: new Date().toISOString(), message: "Fault applied to sandbox" },
    ],
    baseline: {
      requests: 5,
      successes: 5,
      errors: 0,
      p95_ms: 12,
      error_rate: 0,
    },
    during: {
      requests: 5,
      successes: 5,
      errors: 0,
      p95_ms: 512,
      error_rate: 0,
    },
    recovery: null,
    journal_available: false,
    // The prediction of the learner, not judged while the run goes on.
    estimate: { expected_outcome: "deviated", accuracy: null },
  };
  const status = {
    engine: { available: true, version: "3.0.10" },
    target: { healthy: true },
    provider: { configured: false },
    mode: "local-lab",
    active_run_id: null,
  };
  // The progress of the lesson: new, then tried once a run started.
  let progress = "new";
  const server = createServer(async (req, res) => {
    try {
      const chunks = [];
      for await (const part of req) chunks.push(part);
      const body = chunks.length
        ? JSON.parse(Buffer.concat(chunks))
        : undefined;
      calls.push({ url: req.url, method: req.method, body });
      if (!req.url.startsWith(base)) {
        if (req.url === "/api/labs") {
          res.setHeader("Content-Type", "application/json");
          res.end(JSON.stringify(shellLabs));
          return;
        }
        await send(res, shellAssets[req.url.slice(1)]);
        return;
      }
      const url = "/" + req.url.slice(base.length);
      let value;
      if (url === "/api/status") value = status;
      else if (url === "/api/lessons")
        value = {
          lab: "chaos",
          lessons: [chaosLesson("latency", 1, "Slow dependency", progress)],
        };
      else if (url === "/api/scenarios")
        value = [
          {
            id: "latency",
            title: "Slow dependency",
            description: "Observe a slow dependency.",
            hypothesis: "The API stays within 200 ms.",
            learning: ["Separate latency from availability."],
            fault: "delay",
            target: "sandbox API",
            duration_s: 10,
            threshold_ms: 200,
          },
        ];
      else if (url === "/api/runs" && req.method === "GET") value = history;
      else if (url === "/api/runs" || url === "/api/runs/run-1") {
        if (req.method === "POST") progress = "tried";
        value = run;
      } else if (url === "/api/runs/run-1/stop") {
        run.status = "stopped";
        run.phase = "complete";
        run.journal_available = true;
        run.recovery = {
          requests: 5,
          successes: 5,
          errors: 0,
          p95_ms: 13,
          error_rate: 0,
        };
        run.checks = [
          {
            fact: "status",
            op: "in",
            value: ["completed", "deviated"],
            seen: "completed",
            passed: true,
          },
          {
            fact: "rollback_failures",
            op: "equals",
            value: 0,
            seen: 1,
            passed: false,
          },
          {
            fact: "objectives.rto",
            op: "equals",
            value: "met",
            seen: null,
            passed: false,
          },
        ];
        // In the demo stack the run is in Krönika, the web UI of Tumult.
        run.kronika = {
          saved: true,
          url: "http://localhost:14318/experiments/exp-1",
          message: "Saved in Krönika.",
        };
        // The lab checked the run against the SLO of the teaching API.
        run.slo_check = {
          slo: "lab-teaching-api-availability",
          result: "missed",
          command:
            "tumult slo check teaching-api.slo.yaml --journal journal.toon",
          words:
            "Missed by this run: 1 of 4 samples of steady were good (25 %), below the target of 99 %.",
          // The line Test advice of the check
          // (tests/journals/latency-estimate.slo-check.txt).
          band: "freeze",
          reason:
            "The error budget is spent: inject no fault in this environment and only verify fixes.",
        };
        value = run;
      } else if (url === "/api/settings")
        value = {
          configured: req.method !== "DELETE",
          provider: body?.provider || "openai",
          model: body?.model || "test-model",
        };
      else if (url === "/api/ask")
        value = {
          answer:
            '<img src=x onerror="window.pwned=true">\nLatency increased; inspect recovery.',
          provider: "openai",
          model: "test-model",
        };
      // Only the labs shell answers a reset; a lab alone has none.
      else if (url === "/api/reset" && base !== "/")
        value =
          req.method === "POST"
            ? {
                lab: "chaos",
                reset: ["chaos-target"],
                message: "Reset done: chaos-target took the reset.",
              }
            : resetPlan("chaos", 1);
      else {
        await send(res, assets[url === "/" ? "index.html" : url.slice(1)]);
        return;
      }
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(value));
    } catch (error) {
      res.writeHead(500).end(String(error));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    const origin = `http://127.0.0.1:${server.address().port}`;
    await page.goto(origin);
    if (base !== "/") {
      await page
        .getByRole("heading", { name: "Start with the tour." })
        .waitFor();
      // One clear first step: the tour. Then the labs, then Krönika.
      await page.getByRole("link", { name: /Take the tour/ }).waitFor();
      assert.equal(
        await page
          .getByRole("link", { name: /Take the tour/ })
          .getAttribute("href"),
        "tour/",
      );
      assert.equal(
        await page
          .getByRole("link", { name: /Open Krönika/ })
          .getAttribute("href"),
        "http://localhost:14318",
      );
      for (const width of [320, 390, 1440]) {
        await page.setViewportSize({ width, height: 900 });
        assert.equal(
          await page.evaluate(
            () => document.documentElement.scrollWidth <= window.innerWidth,
          ),
          true,
          `home overflow at ${width}px`,
        );
      }
      await page.getByRole("link", { name: /Chaos lab/ }).click();
      await page.waitForURL(`${origin}${base}`);
    }
    // Each lesson card says how far the learner got.
    const card = page.locator('[data-lesson="latency"]');
    await card.waitFor();
    // In the labs shell the lab links back to all labs; alone it has no
    // labs shell to go back to.
    const allLabs = page.getByRole("link", { name: "All labs", exact: true });
    if (base === "/") {
      await page.locator("#engine-status", { hasText: "ready" }).waitFor();
      assert.equal(await allLabs.count(), 0);
    } else {
      await allLabs.waitFor();
      assert.equal(await allLabs.getAttribute("href"), "../");
    }
    assert.equal(
      await card.locator(".lesson-state").textContent(),
      "Not started",
    );
    await card.click();
    const start = page.getByRole("button", {
      name: "Run experiment",
      exact: true,
    });
    assert.equal(await start.isDisabled(), true);
    await page.getByLabel(/I understand this changes only/).check();
    // The run waits for the prediction of the learner.
    assert.equal(await start.isDisabled(), true);
    await page.getByLabel("It breaks while the fault is on.").check();
    await start.click();
    await page
      .getByRole("button", { name: "Stop experiment", exact: true })
      .waitFor();
    assert.deepEqual(
      calls.find((c) => c.method === "POST" && c.url === `${base}api/runs`)
        .body,
      {
        scenario_id: "latency",
        armed: true,
        estimate: { expected_outcome: "deviated" },
      },
    );
    // The prediction is next to the result, judged once the run ends.
    assert.equal(
      await page.locator("#prediction-said").textContent(),
      "You predicted: It breaks while the fault is on.",
    );
    assert.equal(
      await page.locator("#prediction-result").textContent(),
      "Tumult judges it when the run ends.",
    );
    // The track says in words which phases are measured and which one runs.
    const phases = page.getByRole("list", { name: "Experiment phases" });
    assert.deepEqual(await phases.getByRole("listitem").allTextContents(), [
      "Baseline (done)",
      "Fault active (done)",
      "Recovery",
    ]);
    assert.equal(
      await phases.locator('[aria-current="step"]').textContent(),
      "Fault active (done)",
    );
    assert.equal(await page.locator("#checks-panel").isHidden(), true);
    assert.equal(await page.locator("#kronika-panel").isHidden(), true);
    // While the run goes on, the SLO check says when it comes.
    assert.equal(
      await page.locator("#slo-check .slo-result").textContent(),
      "Wait The lab checks the run against the SLO when it ends.",
    );
    assert.equal(await page.locator("#slo-check .slo-advice").count(), 0);
    await page
      .getByRole("button", { name: "Stop experiment", exact: true })
      .click();
    await page.getByRole("link", { name: "Export evidence" }).waitFor();
    assert.equal(
      await page.locator("#prediction-result").textContent(),
      "Not judged. The run ended before Tumult could judge it.",
    );
    // The SLO check of the run, in words, with the command that gave it.
    const slo = page.locator("#slo-check");
    await slo
      .getByRole("heading", { name: "The SLO lab-teaching-api-availability" })
      .waitFor();
    // The verdict and the test advice of the run are two lines, each with
    // a tag: a check names the verdict line, or the advice line, by its own
    // class.
    const verdict = slo.locator(".slo-result");
    assert.equal(
      await verdict.textContent(),
      "Missed Missed by this run: 1 of 4 samples of steady were good (25 %), below the target of 99 %.",
    );
    assert.match(await verdict.getAttribute("class"), /\bfail\b/);
    assert.equal(await verdict.locator(".tag").textContent(), "Missed");
    const advice = slo.locator(".slo-advice");
    assert.equal(await advice.locator(".tag").textContent(), "freeze");
    assert.equal(
      await advice.textContent(),
      "freeze Test advice of this run alone: The error budget is spent: inject no fault in this environment and only verify fixes.",
    );
    assert.equal(
      await slo.locator("code").textContent(),
      "tumult slo check teaching-api.slo.yaml --journal journal.toon",
    );
    // The lesson now has a run that did not pass: tried.
    await card.locator(".lesson-state.tried").waitFor();
    assert.equal(await card.locator(".lesson-state").textContent(), "Tried");
    // The download is the API of this lab, under the path of the lab.
    assert.equal(
      await page
        .getByRole("link", { name: "Export evidence" })
        .evaluate((link) => link.href),
      `${origin}${base}api/runs/run-1/export`,
    );
    const checks = page
      .getByRole("list", { name: "Journal checks" })
      .getByRole("listitem");
    assert.deepEqual(await checks.allTextContents(), [
      "Pass status is one of completed, deviated Journal: completed",
      "Fail rollback_failures is 0 Journal: 1",
      "Fail objectives.rto is met Journal: none",
    ]);
    // The run is saved in Krönika: one link opens it there.
    await page
      .getByRole("heading", { name: "Saved in Krönika", exact: true })
      .waitFor();
    // The link names the page of the lab, so Krönika can link back to it.
    assert.equal(
      await page
        .getByRole("link", { name: "Open the run in Krönika" })
        .getAttribute("href"),
      `http://localhost:14318/experiments/exp-1?lab=${encodeURIComponent(`${origin}${base}`)}`,
    );
    assert.equal(
      await page.locator("#kronika-status").textContent(),
      "Krönika keeps this run in the environment lab, under Tumult Learning Lab. Open it to read its journal, its traces and the DORA rows it counts for.",
    );
    // One next step: the run did not pass its checks, so the lesson again.
    const next = page.locator("#next-step");
    assert.equal(await next.textContent(), 'Run "Slow dependency" again');
    await next.click();
    assert.equal(
      await page.locator("#selected-title").textContent(),
      "Slow dependency",
    );
    await page.getByRole("button", { name: "AI settings" }).click();
    await page.getByLabel("Model", { exact: true }).fill("test-model");
    await page
      .getByLabel("API key", { exact: true })
      .fill("never-store-this-key");
    await page.getByRole("button", { name: "Save connection" }).click();
    await page.getByRole("dialog").waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "AI settings" }).click();
    assert.equal(
      await page.getByLabel("API key", { exact: true }).inputValue(),
      "",
    );
    await page.getByRole("button", { name: "Close settings" }).click();
    await page.getByLabel("Ask your tutor").fill("Explain the results");
    await page.getByRole("button", { name: "Ask tutor", exact: true }).click();
    await page.getByText(/Latency increased; inspect recovery/).waitFor();
    assert.equal(await page.evaluate(() => window.pwned), undefined);
    assert.equal(await page.locator("#tutor-answer img").count(), 0);
    // In the labs shell, Reset sets the target of the lab back. A lab alone
    // has no reset, and its page shows none.
    if (base === "/") {
      assert.equal(await page.locator("#reset-panel").isHidden(), true);
    } else {
      await page.getByText(/Reset sets the target of the lab back/).waitFor();
      await page
        .getByRole("button", { name: "Reset the lab", exact: true })
        .click();
      await page
        .getByRole("status")
        .filter({ hasText: "Reset done: chaos-target took the reset." })
        .waitFor();
      assert.deepEqual(
        calls.find((c) => c.method === "POST" && c.url === `${base}api/reset`)
          .body,
        {},
      );
    }
    assert.deepEqual(
      await page.evaluate(() => ({
        local: Object.keys(window.localStorage),
        session: Object.keys(window.sessionStorage),
      })),
      { local: [], session: [] },
    );
    for (const width of [320, 768, 1024, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
        true,
        `overflow at ${width}px`,
      );
    }
    run.status = "interrupted";
    const why =
      "Krönika did not answer at http://tumultd:4318 (Connection refused). Start the demo stack with make demo.";
    run.kronika = { saved: false, reason: why };
    history = [run];
    await page.getByRole("button", { name: "Refresh", exact: true }).click();
    await page.locator(".history-item").click();
    await page
      .locator("#run-status")
      .filter({ hasText: "interrupted" })
      .waitFor();
    // A run that is not in Krönika says why, and has no link.
    await page
      .getByRole("heading", { name: "Not saved in Krönika", exact: true })
      .waitFor();
    assert.equal(await page.locator("#kronika-status").textContent(), why);
    assert.equal(
      await page.getByRole("link", { name: "Open the run in Krönika" }).count(),
      0,
    );
    assert.equal(
      await page
        .getByRole("button", { name: "Stop experiment", exact: true })
        .isVisible(),
      false,
    );
    // A run of the last lesson that passed its checks: in the labs shell
    // the next step is all labs, and alone it is the learning guide.
    run.status = "completed";
    run.checks = run.checks.map((check) => ({ ...check, passed: true }));
    await page.getByRole("button", { name: "Refresh", exact: true }).click();
    await page.locator(".history-item").click();
    await page
      .locator("#run-status")
      .filter({ hasText: "completed" })
      .waitFor();
    assert.equal(
      await next.textContent(),
      base === "/" ? "Read the learning guide" : "Back to all labs",
    );
    if (process.env.UI_SCREENSHOT)
      await page.screenshot({
        path: process.env.UI_SCREENSHOT,
        fullPage: true,
      });
    assert.equal(
      await page
        .getByRole("link", { name: "Learning guide", exact: true })
        .count(),
      1,
    );
    await page
      .getByRole("link", { name: "Learning guide", exact: true })
      .click();
    await page
      .getByRole("heading", { name: "Turn a fault into understanding." })
      .waitFor();
    for (const width of [320, 768, 1024, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
        true,
        `guide overflow at ${width}px`,
      );
    }
    await page
      .getByRole("link", { name: "Back to the lab", exact: true })
      .click();
    await page.getByRole("heading", { name: "The experiment bench" }).waitFor();
    assert.equal(page.url(), `${origin}${base}`);
    if (base !== "/") {
      await allLabs.click();
      await page.waitForURL(`${origin}/`);
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
}

// A page with the Reset part of the kit, as each lab page holds it.
const resetPage = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Reset</title>
<link rel="stylesheet" href="kit/shell.css"></head>
<body><main>
<div id="reset-panel" hidden>
<p id="reset-help"></p>
<button id="lab-reset" type="button">Reset the lab</button>
<p id="reset-status" role="status" hidden></p>
</div>
</main>
<script type="module">
import { setUpReset } from "./kit/reset.js";
setUpReset();
</script>
</body></html>`;

test("learner reads why Reset is not there, and a lab alone shows no Reset", async () => {
  // What api/reset answers: a status and its body.
  let answer = [
    503,
    { detail: "The labs shell could not read the lab table." },
  ];
  const server = createServer(async (req, res) => {
    if (req.url === "/") {
      res.setHeader("Content-Type", "text/html");
      res.end(resetPage);
      return;
    }
    if (req.url === "/api/reset") {
      res.writeHead(answer[0], { "Content-Type": "application/json" });
      res.end(JSON.stringify(answer[1]));
      return;
    }
    await send(res, assets[req.url.slice(1)]);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    const origin = `http://127.0.0.1:${server.address().port}/`;
    await page.goto(origin);
    // The labs shell failed: the part says why, with no button to press.
    await page.locator("#reset-status").waitFor();
    assert.equal(
      await page.locator("#reset-status").textContent(),
      "Reset is not ready: The labs shell could not read the lab table. Reload this page in a minute.",
    );
    assert.equal(await page.locator("#lab-reset").isHidden(), true);
    // A lab alone answers 404: it has no reset, and the part stays hidden.
    answer = [404, { detail: "Not Found" }];
    await page.reload();
    await page.waitForLoadState("networkidle");
    assert.equal(await page.locator("#reset-panel").isHidden(), true);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});

const KNOWN = "Sign in to Krönika as admin with the password admin.";
const OF_ENV =
  "Sign in to Krönika as admin. The password is the value of DEMO_PASSWORD in the file .env of Tumult, unless you changed it in Krönika.";

test("learner reads how to sign in to Krönika next to each button that opens it", async () => {
  // What the shell says of the sign-in: a status and its body.
  let answer = [200, { password: "admin" }];
  const pages = {
    "/": ["", shellAssets],
    "/tour/": ["/tour/", tourAssets],
    "/chaos/": ["/chaos/", { ...assets, "": assets["index.html"] }],
  };
  const said = {
    "/api/labs": shellLabs,
    "/tour/api/status": {
      mcp: { ready: true, role: "operator", reason: null },
      kronika: "http://localhost:14318",
      running: null,
    },
    "/tour/api/lessons": { lessons: [] },
    "/tour/api/reset": resetPlan("tour", 0),
  };
  const server = createServer(async (req, res) => {
    if (req.url === "/api/sign-in") {
      res.writeHead(answer[0], { "Content-Type": "application/json" });
      res.end(JSON.stringify(answer[1]));
      return;
    }
    if (said[req.url]) {
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify(said[req.url]));
      return;
    }
    const at = Object.keys(pages).findLast((path) => req.url.startsWith(path));
    await send(res, pages[at][1][req.url.slice(at.length)]);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    const origin = `http://127.0.0.1:${server.address().port}`;
    // What each place of the page `path` says once the shell answered.
    const places = async (path) => {
      const asked = page.waitForResponse(`${origin}/api/sign-in`);
      await page.goto(origin + path);
      await asked;
      await page.waitForLoadState("networkidle");
      return page
        .locator("[data-sign-in]")
        .evaluateAll((found) =>
          found.map((place) =>
            place.hidden ? "" : place.textContent.replace(/\s+/g, " ").trim(),
          ),
        );
    };
    // The home page of the labs says it once, above the way to Krönika.
    assert.deepEqual(await places("/"), [KNOWN]);
    // The Tour says it from the start, at the approval and at the saved run.
    assert.deepEqual(await places("/tour/"), [KNOWN, KNOWN, KNOWN]);
    const first = page.locator(".system-status [data-sign-in]");
    assert.equal(await first.isVisible(), true);
    // The words are dark on light, also in the dark box of the Tour.
    assert.deepEqual(
      await first
        .locator("code")
        .last()
        .evaluate((word) => {
          const { color, backgroundColor } = window.getComputedStyle(word);
          return [color, backgroundColor];
        }),
      ["rgb(23, 47, 52)", "rgb(243, 243, 237)"],
    );
    // One click takes a whole word, to copy it.
    await first.locator("code").last().click();
    assert.equal(
      await page.evaluate(() => window.getSelection().toString()),
      "admin",
    );
    // The line stands before the button that opens Krönika.
    for (const [panel, button] of [
      ["#approval-panel", "#approval-link"],
      ["#kronika-panel", "#kronika-link"],
    ])
      assert.equal(
        await page.evaluate(
          ([box, link]) =>
            document
              .querySelector(`${box} [data-sign-in]`)
              .compareDocumentPosition(document.querySelector(link)) ===
            window.Node.DOCUMENT_POSITION_FOLLOWING,
          [panel, button],
        ),
        true,
        panel,
      );
    // The runs of a lab are there for learner and for admin.
    assert.deepEqual(await places("/chaos/"), [
      "Sign in to Krönika as learner or admin with the password admin.",
    ]);
    // A password a person chose is never on the page: it says where it is. So
    // it does when the shell can not say.
    for (const other of [
      [200, { password: null }],
      [500, { detail: "no answer" }],
    ]) {
      answer = other;
      assert.deepEqual(await places("/tour/"), [OF_ENV, OF_ENV, OF_ENV]);
    }
    // A lab alone has no Krönika to sign in to.
    answer = [404, { detail: "Not Found" }];
    assert.deepEqual(await places("/"), [""]);
    assert.deepEqual(await places("/chaos/"), [""]);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});

// A page with the track of the steps of a run, drawn by the kit shell.
const stepsPage = `<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Steps</title>
<link rel="stylesheet" href="kit/shell.css"></head>
<body><main>
<ol id="phase-track" class="phase-track" aria-label="Run steps"></ol>
</main>
<script type="module">
import { renderSteps } from "./kit/shell.js";
const steps = [
  { id: "baseline", title: "Baseline" },
  { id: "load", title: "Load" },
  { id: "compare", title: "Compare the builds" },
];
window.draw = (at, active) =>
  renderSteps(document.getElementById("phase-track"), steps, at, active);
window.ready = true;
</script>
</body></html>`;

test("learner hears which step of a run is done and which one runs now", async () => {
  const server = createServer(async (req, res) => {
    if (req.url === "/") {
      res.setHeader("Content-Type", "text/html");
      res.end(stepsPage);
      return;
    }
    await send(res, assets[req.url.slice(1)]);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  let browser;
  try {
    browser = await chromium.launch({
      headless: true,
      ...(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
        ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
        : {}),
    });
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await page.waitForFunction(() => window.ready);
    const items = page.locator("#phase-track li");
    // A run at its second step: the first is done, the second runs now.
    await page.evaluate(() => window.draw("load", true));
    assert.deepEqual(await items.allTextContents(), [
      "Baseline (done)",
      "Load",
      "Compare the builds",
    ]);
    assert.deepEqual(
      await items.evaluateAll((list) =>
        list.map((item) => item.getAttribute("aria-current")),
      ),
      [null, "step", null],
    );
    // The word done is for a screen reader: the page shows it by colour.
    const said = page.locator("#phase-track .visually-hidden");
    assert.equal(await said.count(), 1);
    const box = await said.boundingBox();
    assert.ok(box.width <= 1 && box.height <= 1, JSON.stringify(box));
    // A run that ended: every step is done, and none runs.
    await page.evaluate(() => window.draw("compare", false));
    assert.deepEqual(await items.allTextContents(), [
      "Baseline (done)",
      "Load (done)",
      "Compare the builds (done)",
    ]);
    assert.equal(await page.locator('[aria-current="step"]').count(), 0);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
});
