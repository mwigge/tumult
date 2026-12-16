// The performance lab: lessons that put the shop under load with oha. The
// learner predicts, runs the lesson, then reads the numbers of the load,
// the p95 of each window, the promises Tumult judged and the checks of the
// lesson. A lesson that compares two builds also shows them side by side,
// with the verdict of tumult perf. Each run says what it did to the SLO of
// the shop, from tumult slo check. The SLO lesson first asks which journey
// the SLO is for, shows the candidate SLIs of the baseline of the learner
// with RED, and the SLO file the run checks. The last lesson runs nothing:
// the learner reads the runs in Krönika and answers its questions. Every
// address is relative to the page, so the lab works under the path the
// labs shell gives it.

import {
  $,
  api,
  formatTime,
  isActive,
  node,
  notice,
  readable,
  renderLessons,
  renderReadLesson,
  renderSloCheck,
  withLabLink,
} from "./kit/shell.js";
import { setUpReset } from "./kit/reset.js";

const state = {
  lessons: [],
  scenarios: new Map(),
  runs: [],
  selected: null,
  run: null,
  activeRunId: null,
  status: null,
  shop: null,
  journeyRight: false,
  starting: false,
  polling: false,
};
// The thresholds a latency SLI rounds the p95 of a baseline up to.
const latencySteps = [100, 200, 250, 300, 500, 1000];
// The steps of a run of a lesson that names none.
const defaultPhases = [
  { id: "prepare", title: "Set the build" },
  { id: "load", title: "Under load" },
  { id: "judge", title: "Read the journal" },
];
const verdictTags = {
  regressed: "Regressed",
  improved: "Improved",
  unchanged: "Unchanged",
  inconclusive: "Inconclusive",
};
const operators = { lte: "at most", gte: "at least", eq: "equal to" };
const checkWords = {
  equals: "is",
  in: "is one of",
  at_least: "is at least",
  at_most: "is at most",
};

function number(value, digits = 0) {
  return Number.isFinite(value) ? value.toFixed(digits) : "—";
}

function ms(value) {
  return Number.isFinite(value) ? `${value.toFixed(1)} ms` : "—";
}

// A promise of the run in words, such as "p95 at most 50 ms".
function promise(objective) {
  const metric = objective.metric.replace(/^load\./, "");
  const words = {
    latency_p50_ms: ["p50", " ms"],
    latency_p95_ms: ["p95", " ms"],
    latency_p99_ms: ["p99", " ms"],
    throughput_rps: ["Throughput", " checkouts a second"],
    error_rate: ["Failed checkouts", ""],
    "probe.checkout.error_rate": ["Failed checkouts of the probe", ""],
    p95_drift_pct: ["Growth of p95 from the first windows to the last", " %"],
  }[metric] || [objective.metric, ""];
  const threshold = metric.endsWith("error_rate")
    ? `${objective.threshold * 100} %`
    : `${objective.threshold}${words[1]}`;
  return `${words[0]} ${operators[objective.operator] || objective.operator} ${threshold}`;
}

function renderStatus() {
  const engine = state.status?.engine || {};
  $("engine-status").textContent = engine.available
    ? `✓ Tumult ${(engine.version || "").replace(/^tumult\s+/i, "")} ready`
    : "⚠ Tumult is not ready. Run make demo again.";
  const shop = state.shop || {};
  $("shop-status").textContent = shop.healthy
    ? `✓ Shop on build ${shop.build}, ${shop.workers_available} of ${shop.workers} workers`
    : `⚠ ${shop.reason || "The shop does not answer."} Run make demo again.`;
  updateRunControls();
}

function lessonOf(id) {
  return state.lessons.find((lesson) => lesson.id === id) || null;
}

function chosenPrediction() {
  const chosen = document.querySelector('input[name="prediction"]:checked');
  return chosen ? Number(chosen.value) : null;
}

// Whether the lesson asks for the journey of its SLO, and the learner has
// not picked the right one yet.
function journeyMissing(lesson) {
  return (
    Boolean(state.scenarios.get(lesson?.id)?.journey) && !state.journeyRight
  );
}

function updateRunControls() {
  const lesson = state.selected;
  const busy = state.activeRunId || state.starting;
  const ready = state.status?.engine?.available && state.shop?.healthy;
  $("run-start").disabled =
    !lesson ||
    Boolean(lesson.locked) ||
    journeyMissing(lesson) ||
    chosenPrediction() === null ||
    Boolean(busy) ||
    !ready;
  $("run-start").textContent = state.starting
    ? "Starting the run…"
    : "Run the lesson";
  $("run-help").textContent = lesson?.locked
    ? lesson.locked
    : state.activeRunId
      ? "A run is going on. Wait until it ends, or stop it."
      : journeyMissing(lesson)
        ? "Pick the journey of the SLO first, then predict."
        : "Predict first. The run sets the build of the shop, and puts it back when it ends.";
}

// The newest completed run of the baseline lesson: the numbers the
// candidate SLIs come from.
function baselineRun() {
  return state.runs.find(
    (run) =>
      run.scenario_id === "baseline" && run.status === "completed" && run.load,
  );
}

// The latency threshold a baseline suggests: its p95 rounded up to a step.
function latencyThreshold(p95) {
  return latencySteps.find((step) => step >= p95) || latencySteps.at(-1);
}

// The candidate SLIs of the shop from the numbers of the baseline: RED,
// one card for the rate, the errors and the duration.
function renderRed() {
  const run = baselineRun();
  const load = run?.load;
  $("red-help").textContent = load
    ? `From your run of "Measure a baseline" on ${formatTime(run.started_at, true)}. Rate, errors and duration of the checkouts: each gives a candidate SLI, or says why not.`
    : 'Run "Measure a baseline" first: its numbers give the candidate SLIs.';
  if (!load) {
    $("red-cards").replaceChildren();
    return;
  }
  const failed = Number.isFinite(load.error_rate) ? load.error_rate : 0;
  const cards = [
    [
      "Rate",
      `${number(load.rps)} a second`,
      "Traffic, not an SLI: it says how many events the budget holds.",
    ],
    [
      "Errors",
      `${(failed * 100).toFixed(1)} % failed`,
      "Availability SLI: a checkout works, no 5xx. The SLO of the shop uses it.",
    ],
    [
      "Duration",
      `p95 ${ms(load.p95_ms)}`,
      `Latency SLI: a checkout takes at most ${latencyThreshold(load.p95_ms)} ms, the p95 rounded up.`,
    ],
  ];
  $("red-cards").replaceChildren(
    ...cards.map(([label, value, detail]) => {
      const card = node("div", undefined, "metric");
      card.append(
        node("span", label, "metric-label"),
        node("strong", value, "metric-value"),
        node("span", detail, "metric-detail"),
      );
      return card;
    }),
  );
}

// The journey the learner picks: the lab says whether the SLO is for it,
// and why. It keeps the answer of a wrong pick back.
async function pickJourney(lessonId, choice) {
  const line = $("journey-result");
  try {
    const judged = await api(
      `/lessons/${encodeURIComponent(lessonId)}/journey`,
      { method: "POST", body: { choice } },
    );
    state.journeyRight = judged.right === true;
    line.className = `question-result ${state.journeyRight ? "pass" : "fail"}`;
    line.replaceChildren(
      node("span", state.journeyRight ? "Right" : "Not this one", "tag"),
      ` ${judged.explain}`,
    );
  } catch (error) {
    state.journeyRight = false;
    line.className = "question-result";
    line.replaceChildren(` ${error.message}`);
  }
  line.hidden = false;
  updateRunControls();
}

// The steps of a lesson that sets the SLO of the shop: the journey, the
// candidate SLIs with RED, and the SLO file the run checks. Hidden for a
// lesson without them.
function renderSloSteps(scenario, locked) {
  const journey = scenario.journey;
  $("slo-steps").hidden = !journey || !scenario.slo;
  state.journeyRight = false;
  if ($("slo-steps").hidden) return;
  $("journey-prompt").textContent = journey.prompt;
  $("journey-result").hidden = true;
  $("journey-choices").replaceChildren(
    ...journey.choices.map((choice, place) => {
      const label = node("label", undefined, "arm-label");
      const input = node("input");
      input.type = "radio";
      input.name = "journey";
      input.value = String(place);
      input.disabled = locked;
      input.addEventListener("change", () => pickJourney(scenario.id, place));
      label.append(input, node("span", choice));
      return label;
    }),
  );
  renderRed();
  $("slo-file").textContent = scenario.slo.file;
  $("slo-text").textContent = scenario.slo.text;
}

function renderLessonCards() {
  renderLessons($("lessons"), state.lessons, {
    selected: state.selected?.id,
    onSelect: selectLesson,
  });
}

function renderPrediction(scenario, locked) {
  $("prediction-prompt").textContent = scenario.predict.prompt;
  $("prediction-choices").replaceChildren(
    ...scenario.predict.choices.map((choice, place) => {
      const label = node("label", undefined, "arm-label");
      const input = node("input");
      input.type = "radio";
      input.name = "prediction";
      input.value = String(place);
      input.disabled = locked;
      input.addEventListener("change", updateRunControls);
      label.append(input, node("span", choice));
      return label;
    }),
  );
}

// The one next step once each answer of a lesson with no run is right: the
// next lesson, or back to all labs after the last one.
function renderReadNext(done) {
  const button = $("read-next");
  button.hidden = !done;
  if (!done) return;
  const index = state.lessons.findIndex(
    (item) => item.id === state.selected?.id,
  );
  const next = state.lessons[index + 1];
  button.textContent = next ? `Next lesson: ${next.title}` : "Back to all labs";
  button.onclick = () => {
    if (!next) window.location.href = "../";
    else selectLesson(lessonOf(next.id) || next);
  };
}

async function answered(result) {
  try {
    await refreshLessons();
  } catch (error) {
    notice(error.message);
  }
  renderReadNext(result.done);
}

// A lesson that runs nothing: what to read in Krönika, and its questions.
// The lab checks the answers.
function selectReadLesson(lesson) {
  $("lesson-detail").hidden = true;
  $("read-detail").hidden = false;
  $("read-title").textContent = lesson.title;
  $("read-description").textContent = lesson.description;
  $("read-teaches").textContent = lesson.teaches;
  renderReadLesson($("read-lesson"), lesson, { onAnswered: answered });
  renderReadNext(lesson.state === "done");
  $("read-title").scrollIntoView({ block: "nearest" });
}

function selectLesson(lesson) {
  const scenario = state.scenarios.get(lesson.id);
  state.selected = lesson;
  renderLessonCards();
  // The run of another lesson goes out of sight, unless it is still going.
  if (state.run && state.run.scenario_id !== lesson.id && !isActive(state.run))
    $("run-panel").hidden = true;
  if (lesson.kind === "read") {
    selectReadLesson(lesson);
    return;
  }
  $("read-detail").hidden = true;
  $("lesson-detail").hidden = false;
  $("lesson-title").textContent = lesson.title;
  $("lesson-description").textContent = lesson.description;
  $("lesson-teaches").textContent = lesson.teaches;
  $("lesson-length").textContent = `${scenario.seconds} s of load`;
  $("lesson-build").textContent = `Build ${scenario.build}`;
  $("lesson-users").textContent = `${scenario.users} users`;
  $("lesson-windows").textContent = `Windows of ${scenario.window_s} s`;
  $("lesson-compare").hidden = !scenario.compare;
  $("lesson-compare").textContent = scenario.compare
    ? `Compared with build ${scenario.compare.baseline}`
    : "";
  $("lesson-promises").replaceChildren(
    ...scenario.objectives.map((objective) => {
      const item = node("li");
      item.append(
        node("span", objective.criticality, "tag"),
        node("span", promise(objective)),
      );
      return item;
    }),
  );
  $("lesson-locked").hidden = !lesson.locked;
  $("lesson-locked").textContent = lesson.locked || "";
  renderSloSteps(scenario, Boolean(lesson.locked));
  renderPrediction(scenario, Boolean(lesson.locked));
  updateRunControls();
  $("lesson-title").scrollIntoView({ block: "nearest" });
}

function renderMetrics(load) {
  const cards = [
    ["Throughput", number(load?.rps), "checkouts a second"],
    ["p50", ms(load?.p50_ms), "half the checkouts are faster"],
    ["p95", ms(load?.p95_ms), "95 in 100 are faster"],
    ["p99", ms(load?.p99_ms), "99 in 100 are faster"],
    [
      "Failed",
      Number.isFinite(load?.error_rate)
        ? `${(load.error_rate * 100).toFixed(1)} %`
        : "—",
      "of the checkouts",
    ],
    ["Checkouts", number(load?.requests), "sent by oha"],
  ];
  $("metrics").replaceChildren(
    ...cards.map(([label, value, detail]) => {
      const card = node("div", undefined, "metric");
      card.append(
        node("span", label, "metric-label"),
        node("strong", load ? value : "—", "metric-value"),
        node(
          "span",
          load ? detail : "Waiting for the journal",
          "metric-detail",
        ),
      );
      return card;
    }),
  );
}

// The p95 of each window as a bar. A window over the p95 the lesson
// promises is drawn in another colour.
function renderWindows(run) {
  const windows = run.load?.windows || [];
  const scenario = state.scenarios.get(run.scenario_id);
  const promised = scenario?.objectives.find(
    (item) => item.metric === "load.latency_p95_ms" && item.operator === "lte",
  )?.threshold;
  const values = windows.map((window) => window.p95_ms || 0);
  const highest = Math.max(1, promised || 0, ...values);
  const seconds = scenario?.window_s || 2;
  $("windows-chart").replaceChildren(
    ...values.map((value, index) => {
      const bar = node("span", undefined, "window-bar");
      bar.style.height = `${Math.max(1, (value / highest) * 100)}%`;
      if (promised && value > promised) bar.classList.add("over");
      bar.title = `${index * seconds} to ${(index + 1) * seconds} s: p95 ${ms(value)}`;
      return bar;
    }),
  );
  $("windows-axis").replaceChildren(
    ...(values.length
      ? [node("span", "0 s"), node("span", `${values.length * seconds} s`)]
      : []),
  );
  $("windows-caption").textContent = values.length
    ? `Each bar is one window of ${seconds} s. The top is ${ms(highest)}${highest === promised ? ", the p95 the run promises" : ""}.`
    : "The windows appear when the run ends.";
  $("windows-chart").setAttribute(
    "aria-label",
    values.length
      ? `p95 of ${values.length} windows of ${seconds} s: first ${ms(values[0])}, highest ${ms(Math.max(...values))}, last ${ms(values.at(-1))}.`
      : "The windows appear when the run ends.",
  );
}

function renderObjectives(run) {
  const objectives = run.objectives || [];
  $("objectives-panel").hidden = !objectives.length;
  $("run-objectives").replaceChildren(
    ...objectives.map((objective) => {
      const met = objective.state === "met";
      const item = node("li", undefined, met ? "pass" : "fail");
      item.append(
        node("span", readable(objective.state), "tag"),
        node("span", promise(objective)),
        node(
          "span",
          `Measured: ${number(objective.observed, 1)} · ${objective.criticality}`,
          "small muted",
        ),
      );
      return item;
    }),
  );
}

function renderPredictionResult(run) {
  const prediction = run.prediction;
  const judged = prediction && typeof prediction.right === "boolean";
  $("prediction-panel").hidden = !prediction;
  if (!prediction) return;
  const line = $("prediction-result");
  line.className = `question-result ${judged ? (prediction.right ? "pass" : "fail") : ""}`;
  // A run that ended with no numbers keeps the answer for the next run; a
  // lesson that compares builds keeps it until tumult perf gave a verdict.
  const missing = state.scenarios.get(run.scenario_id)?.compare
    ? "no verdict"
    : "no numbers";
  const waiting = isActive(run)
    ? "The answer comes when the run ends."
    : `This run gave ${missing}, so the answer waits for your next run.`;
  line.replaceChildren(
    node(
      "span",
      judged ? (prediction.right ? "Right" : "Not quite") : "Wait",
      "tag",
    ),
    ` You predicted: ${prediction.chosen}. `,
    judged
      ? `${prediction.right ? "" : `The answer: ${prediction.answer}. `}${prediction.explain}`
      : waiting,
  );
}

// One build of a comparison: its p95 and the runs and windows it rests on.
function sideCard(label, build, side) {
  const card = node("div", undefined, "metric");
  const runs = side?.runs;
  card.append(
    node("span", `${label}: build ${side?.version || build}`, "metric-label"),
    node("strong", ms(side?.p95_ms), "metric-value"),
    node(
      "span",
      side
        ? `p95 over ${number(side.samples)} windows in ${number(runs)} ${runs === 1 ? "run" : "runs"}`
        : "Waiting for tumult perf",
      "metric-detail",
    ),
  );
  return card;
}

// The two builds of a lesson that compares them, side by side, and the
// verdict of tumult perf in words.
function renderComparison(run) {
  const builds = state.scenarios.get(run.scenario_id)?.compare;
  $("compare-panel").hidden = !builds;
  if (!builds) return;
  const comparison = run.comparison || {};
  $("compare-sides").replaceChildren(
    sideCard("Baseline", builds.baseline, comparison.baseline),
    sideCard("New build", builds.candidate, comparison.candidate),
  );
  const verdict = comparison.verdict;
  const good = verdict === "improved" || verdict === "unchanged";
  const line = $("compare-verdict");
  line.className = `question-result ${verdict ? (good ? "pass" : "fail") : ""}`;
  const waiting = isActive(run)
    ? "tumult perf compares the two builds once the journal passes its checks."
    : "tumult perf gave no verdict for this run. What happened says why.";
  // The tag names the verdict, so the words go on after their first one.
  const words = (comparison.words || "").replace(/^[A-Z][a-z]+\. /, "");
  line.replaceChildren(
    node("span", verdictTags[verdict] || "No verdict", "tag"),
    ` ${words || waiting}`,
  );
  $("compare-command-line").hidden = !comparison.command;
  $("compare-command").textContent = comparison.command || "";
}

// The steps of the run, from the lesson: done, current or to come.
function renderPhases(run, active) {
  const steps = state.scenarios.get(run.scenario_id)?.phases || defaultPhases;
  const current = steps.findIndex((step) => step.id === run.phase);
  $("phase-track").replaceChildren(
    ...steps.map((step, index) => {
      const item = node("li", step.title);
      item.dataset.phase = step.id;
      item.classList.toggle("done", !active || index < current);
      item.classList.toggle("current", active && index === current);
      return item;
    }),
  );
}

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

// In the demo stack the lab asks Krönika for each run once it ends, and
// links to the run and to the Performance page of the shop.
function renderKronika(run) {
  const kronika = run.kronika;
  const performance = state.scenarios.get(run.scenario_id)?.performance_url;
  $("kronika-panel").hidden = !kronika;
  if (!kronika) return;
  const link = /^https?:\/\//.test(kronika.url || "") ? kronika.url : "";
  const saved = kronika.saved === true && Boolean(link);
  $("kronika-title").textContent = saved
    ? "Saved in Krönika"
    : "Not saved in Krönika";
  $("kronika-status").textContent = saved
    ? "Krönika keeps this run in the environment lab, under Tumult Learning Lab. Sign in there to read its steps, its trace and the DORA rows it counts for. The Performance page compares the builds of the shop."
    : kronika.reason || "The lab could not ask Krönika for this run.";
  $("kronika-link").hidden = !saved;
  if (saved) $("kronika-link").href = withLabLink(link);
  else $("kronika-link").removeAttribute("href");
  const showPerformance = /^https?:\/\//.test(performance || "");
  $("performance-link").hidden = !showPerformance;
  if (showPerformance) $("performance-link").href = performance;
}

// The one next step after a run: the next lesson once this one is done,
// else this lesson again; after the last lesson, back to all labs.
function renderNextStep(run) {
  const button = $("next-step");
  button.hidden = isActive(run);
  if (button.hidden) return;
  const index = state.lessons.findIndex((item) => item.id === run.scenario_id);
  const passed = run.status === "completed";
  const next = passed ? state.lessons[index + 1] : state.lessons[index];
  button.textContent = !next
    ? "Back to all labs"
    : passed
      ? `Next lesson: ${next.title}`
      : `Run "${next.title}" again`;
  button.onclick = () => {
    if (!next) window.location.href = "../";
    else selectLesson(lessonOf(next.id) || next);
  };
}

function renderRun(run) {
  state.run = run;
  const active = isActive(run);
  if (active) state.activeRunId = run.id;
  else if (state.activeRunId === run.id) state.activeRunId = null;
  $("run-panel").hidden = false;
  $("run-title").textContent = run.title || "The run";
  $("run-status").textContent = readable(run.status);
  $("run-description").textContent = active
    ? `${run.users} users on build ${run.build} for ${run.seconds} s. The numbers come when the run ends.`
    : `Run ${readable(run.status)}${run.finished_at ? ` · ${formatTime(run.finished_at, true)}` : ""}. Tumult status: ${run.native_status || "none"}.`;
  renderPhases(run, active);
  renderMetrics(run.load);
  renderWindows(run);
  renderObjectives(run);
  renderSloCheck($("slo-check"), run);
  renderComparison(run);
  renderPredictionResult(run);
  $("verdict-panel").hidden = active || !run.explanation;
  $("verdict-title").textContent =
    run.status === "completed" ? "Lesson done" : "What happened";
  $("verdict-explanation").textContent = run.explanation || "";
  renderChecks(run);
  renderKronika(run);
  renderNextStep(run);
  $("run-stop").hidden = !active;
  $("run-stop").disabled = false;
  const base = `api/runs/${encodeURIComponent(run.id)}`;
  $("export-run").hidden = active;
  $("export-run").href = `${base}/export`;
  $("export-journal").hidden = !run.journal_available;
  $("export-journal").href = `${base}/journal`;
  $("export-experiment").hidden = !run.journal_available;
  $("export-experiment").href = `${base}/experiment`;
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

async function refreshLessons() {
  state.lessons = (await api("/lessons")).lessons;
  if (state.selected) state.selected = lessonOf(state.selected.id);
  renderLessonCards();
}

async function refreshHistory() {
  const runs = await api("/runs");
  state.runs = runs;
  // A new baseline gives the SLO lesson new candidate SLIs.
  if (!$("slo-steps").hidden) renderRed();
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
      : [node("p", "No run yet. Start with the first lesson.", "empty-state")]),
  );
}

async function openRun(id) {
  renderRun(await api(`/runs/${encodeURIComponent(id)}`));
  $("run-panel").scrollIntoView({ behavior: "smooth", block: "nearest" });
}

async function startRun() {
  const choice = chosenPrediction();
  if ($("run-start").disabled || choice === null) return;
  state.starting = true;
  notice();
  updateRunControls();
  try {
    // One call starts the run with the prediction, so no answer can come
    // before it.
    renderRun(
      await api(`/lessons/${encodeURIComponent(state.selected.id)}/runs`, {
        method: "POST",
        body: { choice },
      }),
    );
    $("run-panel").scrollIntoView({ behavior: "smooth", block: "nearest" });
    await refreshHistory();
  } catch (error) {
    notice(error.message);
  } finally {
    state.starting = false;
    updateRunControls();
  }
}

async function stopRun() {
  if (!state.run || !isActive(state.run)) return;
  $("run-stop").disabled = true;
  $("run-stop").textContent = "Stopping and putting the shop back…";
  try {
    renderRun(
      await api(`/runs/${encodeURIComponent(state.run.id)}/stop`, {
        method: "POST",
        body: {},
      }),
    );
    await refreshHistory();
  } catch (error) {
    notice(error.message);
    $("run-stop").disabled = false;
  } finally {
    $("run-stop").textContent = "Stop the run";
  }
}

async function poll() {
  if (state.polling || document.hidden) return;
  state.polling = true;
  try {
    const watched = state.run && isActive(state.run) ? state.run.id : null;
    [state.status, state.shop] = await Promise.all([
      api("/status"),
      api("/shop"),
    ]);
    state.activeRunId = state.status.active_run_id || null;
    renderStatus();
    if (watched) {
      renderRun(await api(`/runs/${encodeURIComponent(watched)}`));
      if (!isActive(state.run)) {
        await refreshLessons();
        await refreshHistory();
        renderNextStep(state.run);
      }
    }
  } catch (error) {
    $("engine-status").textContent = "⚠ The lab does not answer";
    $("shop-status").textContent = `Trying again: ${error.message}`;
  } finally {
    state.polling = false;
  }
}

// The first lesson that is not done and not locked: the one next step.
function nextLesson() {
  return (
    state.lessons.find(
      (lesson) => lesson.state !== "done" && lesson.state !== "locked",
    ) ||
    state.lessons.at(-1) ||
    null
  );
}

async function initialize() {
  try {
    const [status, shop, lessons, scenarios] = await Promise.all([
      api("/status"),
      api("/shop"),
      api("/lessons"),
      api("/scenarios"),
    ]);
    state.status = status;
    state.shop = shop;
    state.lessons = lessons.lessons;
    state.scenarios = new Map(scenarios.map((item) => [item.id, item]));
    state.activeRunId = status.active_run_id || null;
    renderStatus();
    const first = nextLesson();
    if (first) selectLesson(first);
    else renderLessonCards();
    await refreshHistory();
    if (status.active_run_id) await openRun(status.active_run_id);
  } catch (error) {
    notice(
      `The lab did not load: ${error.message} Reload the page. If it still does not load, run make demo again.`,
    );
    $("lessons").replaceChildren(
      node("p", "The lessons could not be loaded.", "muted"),
    );
  }
  setInterval(poll, 1500);
}

$("run-start").addEventListener("click", startRun);
$("run-stop").addEventListener("click", stopRun);
$("refresh-history").addEventListener("click", () =>
  refreshHistory().catch((error) => notice(error.message)),
);
setUpReset();
initialize();
