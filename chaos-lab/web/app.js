import {
  $,
  api,
  createTutor,
  formatTime,
  inLabsShell,
  isActive,
  markStep,
  node,
  notice,
  readable,
  renderLessons,
  renderSloCheck,
  withLabLink,
} from "./kit/shell.js";
import { setUpReset } from "./kit/reset.js";
import { setUpSignIn } from "./kit/sign-in.js";

const state = {
  scenarios: [],
  // The lessons with their progress, as `api/lessons` gives them.
  lessons: [],
  selected: null,
  run: null,
  activeRunId: null,
  status: null,
  starting: false,
  polling: false,
  // Whether the page runs in the labs shell, with all labs to go back to.
  inShell: false,
};
const phases = [
  ["baseline", "Baseline"],
  ["during", "Fault active"],
  ["recovery", "Recovery"],
];
const tutor = createTutor({ currentRun: () => state.run });
// What to do when Tumult or the sandbox is not ready, in the words of
// every lab and of docs/get-started/fix-a-lab.md.
const NOT_READY =
  "Reload this page in a minute. If it stays, run make lab-reset LAB=chaos.";

// The outcome the learner predicts, as Tumult names it, or undefined.
function prediction() {
  return document.querySelector('input[name="prediction"]:checked')?.value;
}

// The words of a predicted outcome, as its choice on the page reads.
function predictionWords(outcome) {
  const choice = document.querySelector(
    `input[name="prediction"][value="${outcome}"]`,
  );
  return choice?.labels?.[0]?.textContent.trim() || readable(outcome);
}

function selectedLesson() {
  return state.lessons.find((lesson) => lesson.id === state.selected?.id);
}

function updateRunControls() {
  $("run-start").disabled =
    !state.selected ||
    !!selectedLesson()?.locked ||
    !prediction() ||
    !$("armed").checked ||
    state.starting ||
    !!state.activeRunId ||
    !state.status?.engine?.available ||
    !state.status?.target?.healthy;
  $("run-start").textContent = state.starting
    ? "Starting experiment…"
    : "Run experiment";
}

function renderStatus(status) {
  state.status = status;
  state.activeRunId = status.active_run_id || null;
  const engine = status.engine || {};
  $("engine-status").textContent = engine.available
    ? `✓ Tumult ${(engine.version || "engine").replace(/^tumult\s+/i, "")} ready`
    : `⚠ Tumult is not ready. ${NOT_READY}`;
  $("target-status").textContent = status.target?.healthy
    ? "✓ Sandbox responding"
    : `⚠ The sandbox is not ready. ${NOT_READY}`;
  tutor.renderProvider(status.provider);
  updateRunControls();
}

// Draw a card per lesson with its progress: done, tried, not started or
// locked. A card opens the lesson with its hypothesis and the run controls.
function renderLessonCards() {
  if (!state.lessons.length) {
    $("scenarios").replaceChildren(
      node(
        "p",
        "No lessons are available. Check the lab service configuration.",
        "muted",
      ),
    );
    return;
  }
  renderLessons($("scenarios"), state.lessons, {
    selected: state.selected?.id,
    onSelect: (lesson) => {
      const scenario = state.scenarios.find((item) => item.id === lesson.id);
      if (scenario) selectScenario(scenario);
    },
  });
}

async function refreshLessons() {
  state.lessons = (await api("/lessons")).lessons;
  renderLessonCards();
  updateRunControls();
}

function selectScenario(scenario) {
  state.selected = scenario;
  $("armed").checked = false;
  document
    .querySelectorAll('input[name="prediction"]')
    .forEach((choice) => (choice.checked = false));
  $("scenario-detail").hidden = false;
  $("selected-title").textContent = scenario.title;
  $("scenario-description").textContent = scenario.description;
  $("scenario-duration").textContent =
    `Up to ${scenario.duration_s}s fault window`;
  $("scenario-hypothesis").textContent = scenario.hypothesis;
  $("scenario-target").textContent = `Target: ${readable(scenario.target)}`;
  $("scenario-fault").textContent = `Fault: ${readable(scenario.fault)}`;
  const learning = Array.isArray(scenario.learning)
    ? scenario.learning
    : [scenario.learning];
  $("scenario-learning").replaceChildren(
    ...learning.filter(Boolean).map((item) => node("li", item)),
  );
  renderLessonCards();
  updateRunControls();
}

// The prediction of the run next to its result, and how Tumult judged it
// once the run ended: 1 when the run measured what the learner predicted.
function renderPrediction(run) {
  const estimate = run.estimate;
  $("prediction-panel").hidden = !estimate;
  if (!estimate) return;
  $("prediction-said").textContent =
    `You predicted: ${predictionWords(estimate.expected_outcome)}`;
  let result = "Not judged. The run ended before Tumult could judge it.";
  if (isActive(run)) result = "Tumult judges it when the run ends.";
  else if (estimate.accuracy === 1)
    result = "Right. Tumult measured what you predicted (estimate accuracy 1).";
  else if (estimate.accuracy === 0)
    result =
      "Not this time. Tumult measured another outcome (estimate accuracy 0). Compare the fault window with your prediction.";
  $("prediction-result").textContent = result;
}

function metricValue(value) {
  return Number.isFinite(value) ? `${Math.round(value)} ms` : "—";
}

// How a lesson check compares a fact of the journal with its value.
const checkWords = {
  equals: "is",
  in: "is one of",
  at_least: "is at least",
  at_most: "is at most",
};

function factValue(value) {
  if (value === null || value === undefined) return "none";
  return Array.isArray(value) ? value.join(", ") : String(value);
}

function renderChecks(run) {
  const checks = Array.isArray(run.checks) ? run.checks : [];
  $("checks-panel").hidden = !checks.length;
  $("run-checks").replaceChildren(
    ...checks.map((check) => {
      const item = node("li", undefined, check.passed ? "pass" : "fail");
      const rule = node("span");
      rule.append(
        node("code", check.fact),
        ` ${checkWords[check.op] || check.op} ${factValue(check.value)}`,
      );
      item.append(
        node("span", check.passed ? "Pass" : "Fail", "tag"),
        " ",
        rule,
        " ",
        node("span", `Journal: ${factValue(check.seen)}`, "small muted"),
      );
      return item;
    }),
  );
}

// In the demo stack the lab asks Krönika for each run once it ends: saved,
// with a link to the run there, or the reason it is not there. A lab alone
// sends nothing and shows nothing.
function renderKronika(run) {
  const kronika = run.kronika;
  $("kronika-panel").hidden = !kronika;
  if (!kronika) return;
  const link = /^https?:\/\//.test(kronika.url || "") ? kronika.url : "";
  const saved = kronika.saved === true && Boolean(link);
  $("kronika-title").textContent = saved
    ? "Saved in Krönika"
    : "Not saved in Krönika";
  $("kronika-status").textContent = saved
    ? "Krönika keeps this run in the environment lab, under Tumult Learning Lab. Open it to read its journal, its traces and the DORA rows it counts for."
    : kronika.reason || "The lab could not ask Krönika for this run.";
  $("kronika-link").hidden = !saved;
  if (saved) $("kronika-link").href = withLabLink(link);
  else $("kronika-link").removeAttribute("href");
}

function renderMetrics(run) {
  const maximum = Math.max(
    1,
    ...phases.map(([key]) => Number(run[key]?.p95_ms) || 0),
  );
  const descriptions = [];
  $("metrics").replaceChildren(
    ...phases.map(([key, title]) => {
      const metric = run[key];
      const card = node("div", undefined, "metric");
      card.append(
        node("span", title, "metric-label"),
        node("strong", metricValue(metric?.p95_ms), "metric-value"),
      );
      const errors =
        metric && Number.isFinite(metric.error_rate)
          ? `${(metric.error_rate * 100).toFixed(1)}% errors`
          : "Awaiting samples";
      card.append(
        node(
          "span",
          metric ? `${errors} · ${metric.requests} requests` : errors,
          "metric-detail",
        ),
      );
      return card;
    }),
  );
  $("latency-chart").replaceChildren(
    ...phases.map(([key, title]) => {
      const value = run[key]?.p95_ms;
      const row = node("div", undefined, "chart-row");
      const track = node("div", undefined, "chart-bar-track");
      const bar = node("progress", undefined, "chart-bar");
      bar.max = maximum;
      bar.value = Number.isFinite(value) ? Math.max(0, value) : 0;
      bar.setAttribute("aria-label", `${title} p95 response time`);
      track.append(bar);
      row.append(
        node("span", title),
        track,
        node("span", metricValue(value), "chart-value"),
      );
      descriptions.push(`${title}: ${metricValue(value)}`);
      return row;
    }),
  );
  $("latency-chart").setAttribute(
    "aria-label",
    `Measured p95 response times. ${descriptions.join(". ")}`,
  );
}

// The one next step after a run: the next lesson once the run passed its
// checks, else this lesson again. After the last lesson: all labs in the
// labs shell, or the learning guide of a lab alone.
function renderNextStep(run) {
  const button = $("next-step");
  button.hidden = isActive(run);
  if (button.hidden) return;
  const index = state.scenarios.findIndex(
    (item) => item.id === run.scenario_id,
  );
  const checks = Array.isArray(run.checks) ? run.checks : [];
  const passed =
    run.status === "completed" && checks.every((check) => check.passed);
  const next = passed ? state.scenarios[index + 1] : state.scenarios[index];
  if (next) {
    button.textContent = passed
      ? `Next lesson: ${next.title}`
      : `Run "${next.title}" again`;
    button.onclick = () => {
      selectScenario(next);
      $("scenario-detail").scrollIntoView({ block: "nearest" });
    };
    return;
  }
  button.textContent = state.inShell
    ? "Back to all labs"
    : "Read the learning guide";
  button.onclick = () => {
    window.location.href = state.inShell ? "../" : "guide.html";
  };
}

function renderRun(run) {
  state.run = run;
  const active = isActive(run);
  if (active) state.activeRunId = run.id;
  else if (state.activeRunId === run.id) state.activeRunId = null;
  $("run-panel").hidden = false;
  $("run-title").textContent =
    run.title ||
    state.scenarios.find((item) => item.id === run.scenario_id)?.title ||
    "Experiment results";
  $("run-status").textContent = readable(run.status);
  $("run-description").textContent = active
    ? `Experiment in progress · ${readable(run.phase)}. Measurements appear when Tumult ends the run.`
    : `Experiment ${readable(run.status)}${run.finished_at ? ` · ${formatTime(run.finished_at, true)}` : ""}.`;
  const phaseIndex = phases.findIndex(([key]) => key === run.phase);
  document.querySelectorAll("[data-phase]").forEach((element, index) => {
    markStep(
      element,
      !!run[element.dataset.phase],
      active && index === phaseIndex,
    );
  });
  renderMetrics(run);
  $("verdict-panel").hidden = !run.verdict && !run.explanation;
  $("verdict-title").textContent = readable(run.verdict) || "What happened";
  $("verdict-explanation").textContent = run.explanation || "";
  renderSloCheck($("slo-check"), run);
  renderPrediction(run);
  renderChecks(run);
  renderKronika(run);
  renderNextStep(run);
  $("run-stop").hidden = !active;
  $("run-stop").disabled = false;
  $("run-stop").textContent = "Stop experiment";
  $("export-run").hidden = active;
  $("export-run").href = `api/runs/${encodeURIComponent(run.id)}/export`;
  $("export-journal").hidden = !run.journal_available;
  $("export-journal").href = `api/runs/${encodeURIComponent(run.id)}/journal`;
  $("export-experiment").href =
    `api/runs/${encodeURIComponent(run.id)}/experiment`;
  $("export-experiment").hidden = !run.journal_available;
  $("run-events").replaceChildren(
    ...(run.events || []).map((event) => {
      const item = node("li");
      const time = node("time", formatTime(event.at));
      time.dateTime = event.at;
      item.append(time, document.createTextNode(event.message));
      return item;
    }),
  );
  updateRunControls();
}

async function refreshHistory() {
  const runs = await api("/runs");
  $("history-list").replaceChildren(
    ...(runs.length
      ? runs.map((run) => {
          const button = node("button", undefined, "history-item");
          const description = node("span");
          description.append(
            node("strong", run.title || run.scenario_id),
            node("time", formatTime(run.started_at, true)),
          );
          button.append(description, node("span", readable(run.status), "tag"));
          button.addEventListener("click", () =>
            openRun(run.id).catch((error) => notice(error.message)),
          );
          return button;
        })
      : [
          node(
            "p",
            "Your first run starts a trail of evidence.",
            "empty-state",
          ),
        ]),
  );
}

async function openRun(id) {
  renderRun(await api(`/runs/${encodeURIComponent(id)}`));
  $("run-panel").scrollIntoView({ behavior: "smooth", block: "nearest" });
}

async function startRun() {
  if ($("run-start").disabled) return;
  state.starting = true;
  notice();
  updateRunControls();
  try {
    renderRun(
      await api("/runs", {
        method: "POST",
        body: {
          scenario_id: state.selected.id,
          armed: true,
          estimate: { expected_outcome: prediction() },
        },
      }),
    );
    $("armed").checked = false;
    $("run-panel").scrollIntoView({ behavior: "smooth", block: "nearest" });
    await Promise.all([refreshHistory(), refreshLessons()]);
  } catch (error) {
    notice(error.message);
  } finally {
    state.starting = false;
    updateRunControls();
  }
}

async function stopRun() {
  if (!state.run || !isActive(state.run)) return;
  const runId = state.run.id;
  $("run-stop").disabled = true;
  $("run-stop").textContent = "Stopping and cleaning up…";
  try {
    const result = await api(`/runs/${encodeURIComponent(runId)}/stop`, {
      method: "POST",
      body: {},
    });
    renderRun(
      result?.id ? result : await api(`/runs/${encodeURIComponent(runId)}`),
    );
    await Promise.all([refreshHistory(), refreshLessons()]);
  } catch (error) {
    notice(error.message);
    $("run-stop").disabled = false;
  }
}

async function poll() {
  if (state.polling || document.hidden) return;
  state.polling = true;
  try {
    const previousActive = state.activeRunId;
    const status = await api("/status");
    renderStatus(status);
    const id =
      state.run && isActive(state.run)
        ? state.run.id
        : !state.run
          ? status.active_run_id
          : null;
    if (id) renderRun(await api(`/runs/${encodeURIComponent(id)}`));
    if (previousActive && !state.activeRunId)
      await Promise.all([refreshHistory(), refreshLessons()]);
  } catch (error) {
    $("engine-status").textContent = "⚠ Lab connection interrupted";
    $("target-status").textContent = `Retrying automatically: ${error.message}`;
    state.status = null;
    updateRunControls();
  } finally {
    state.polling = false;
  }
}

$("armed").addEventListener("change", updateRunControls);
$("prediction").addEventListener("change", updateRunControls);
$("run-start").addEventListener("click", startRun);
$("run-stop").addEventListener("click", stopRun);
$("refresh-history").addEventListener("click", () =>
  refreshHistory().catch((error) => notice(error.message)),
);

async function initialize() {
  try {
    const [status, scenarios, lessons, inShell] = await Promise.all([
      api("/status"),
      api("/scenarios"),
      api("/lessons"),
      inLabsShell(),
    ]);
    state.inShell = inShell;
    $("all-labs").hidden = !inShell;
    renderStatus(status);
    state.scenarios = scenarios;
    state.lessons = lessons.lessons;
    renderLessonCards();
    if (scenarios.length) selectScenario(scenarios[0]);
    await refreshHistory();
    if (status.active_run_id) await openRun(status.active_run_id);
  } catch (error) {
    notice(
      `Couldn’t load the lab: ${error.message} Reload this page after the service is available.`,
    );
    $("scenarios").replaceChildren(
      node("p", "Lessons could not be loaded.", "muted"),
    );
  }
  setInterval(poll, 1500);
}

initialize();
setUpReset();
setUpSignIn();
