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

test("learner takes the tour from the labs shell and opens the run in Krönika", async () => {
  const calls = [];
  const lessons = {
    lessons: [
      {
        id: "first-run",
        title: "Run your first experiment",
        summary:
          "Ask Tumult what it can do, check one experiment, then run it.",
        learn: ["Each run is saved in Krönika, the web UI of Tumult."],
        steps: ["tumult_discover", "tumult_validate", "tumult_run_experiment"],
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
  const result = {
    steps: [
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
      {
        tool: "tumult_run_experiment",
        title: "Run",
        ok: true,
        said: "completed in 3.2 seconds",
      },
    ],
    run: {
      id: "run-1",
      title: "Demo — PostgreSQL connection kill",
      status: "completed",
      expected: "completed",
      as_planned: true,
    },
    kronika: {
      saved: true,
      url: "http://localhost:14318/experiments/run-1",
      message: "Saved in Krönika.",
    },
  };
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
          running: null,
        };
      else if (req.url === "/tour/api/lessons") value = lessons;
      else if (req.url === "/tour/api/lessons/first-run/runs") value = result;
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
    await page.getByLabel(/I understand this breaks a part/).check();
    await run.click();
    await page
      .getByRole("heading", { name: "Saved in Krönika", exact: true })
      .waitFor();
    assert.deepEqual(calls.find((c) => c.method === "POST").body, {
      experiment: "postgres",
      armed: true,
    });
    assert.equal(
      await page
        .getByRole("link", { name: "Open the run in Krönika" })
        .getAttribute("href"),
      "http://localhost:14318/experiments/run-1",
    );
    const steps = page
      .getByRole("list", { name: "What happened" })
      .getByRole("listitem");
    assert.deepEqual(await steps.allTextContents(), [
      "Pass Discover · tumult_discover 12 plugins, 34 actions",
      "Pass Validate · tumult_validate Valid: 'Demo — PostgreSQL connection kill'",
      "Pass Run · tumult_run_experiment completed in 3.2 seconds",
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
  };
  const status = {
    engine: { available: true, version: "2.22.0" },
    target: { healthy: true },
    provider: { configured: false },
    mode: "local-lab",
    active_run_id: null,
  };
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
      else if (url === "/api/runs" || url === "/api/runs/run-1") value = run;
      else if (url === "/api/runs/run-1/stop") {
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
    await page.getByRole("button", { name: /Slow dependency/ }).click();
    assert.equal(
      await page
        .getByRole("button", { name: "Run experiment", exact: true })
        .isDisabled(),
      true,
    );
    await page.getByLabel(/I understand this changes only/).check();
    await page
      .getByRole("button", { name: "Run experiment", exact: true })
      .click();
    await page
      .getByRole("button", { name: "Stop experiment", exact: true })
      .waitFor();
    assert.deepEqual(
      calls.find((c) => c.method === "POST" && c.url === `${base}api/runs`)
        .body,
      { scenario_id: "latency", armed: true },
    );
    assert.equal(await page.locator("#checks-panel").isHidden(), true);
    assert.equal(await page.locator("#kronika-panel").isHidden(), true);
    await page
      .getByRole("button", { name: "Stop experiment", exact: true })
      .click();
    await page.getByRole("link", { name: "Export evidence" }).waitFor();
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
    assert.equal(
      await page
        .getByRole("link", { name: "Open the run in Krönika" })
        .getAttribute("href"),
      "http://localhost:14318/experiments/exp-1",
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
    assert.deepEqual(errors, []);
  } finally {
    await browser?.close();
    await new Promise((resolve) => server.close(resolve));
  }
}
