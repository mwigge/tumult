// The DR lab: lessons that break the orders database of the lab pair and
// measure how it comes back. The learner predicts, runs the lesson, then
// reads the RTO and the RPO the run measured, the promises Tumult judged
// and the checks of the lesson. Every address is relative to the page, so
// the lab works under the path the labs shell gives it.

import {
  $,
  api,
  formatTime,
  isActive,
  node,
  notice,
  readable,
  renderLessons,
} from "./kit/shell.js";
import { setUpReset } from "./kit/reset.js";

const state = {
  lessons: [],
  scenarios: new Map(),
  selected: null,
  run: null,
  activeRunId: null,
  status: null,
  pair: null,
  starting: false,
  polling: false,
};
const checkWords = {
  equals: "is",
  in: "is one of",
  at_least: "is at least",
  at_most: "is at most",
};

function seconds(value) {
  return Number.isFinite(value) ? `${value.toFixed(1)} s` : "none";
}

function stepWords(name) {
  const text = name.replaceAll("-", " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

// What the pair and the orders app say now, one line each.
function renderPair() {
  const pair = state.pair || {};
  const primary = pair.primary || {};
  const standby = pair.standby || {};
  const orders = pair.orders || {};
  $("primary-status").textContent =
    primary.takes_writes === true
      ? "✓ The primary takes writes"
      : `⚠ The primary takes no writes: ${primary.error || `it is ${primary.state || "not known"}`}`;
  $("standby-status").textContent =
    standby.replication === "streaming"
      ? "✓ The standby streams a copy"
      : `The standby is ${standby.state || "not known"}${standby.replication ? `, ${standby.replication}` : ""}${standby.takes_writes === true ? ", and takes writes" : ""}`;
  $("orders-status").textContent = orders.takes_orders
    ? `✓ The orders app writes to ${orders.server}`
    : `⚠ The orders app takes no orders: ${orders.error || "it does not answer"}. Press Reset the lab.`;
}

function renderStatus() {
  const engine = state.status?.engine || {};
  $("engine-status").textContent = engine.available
    ? `✓ Tumult ${(engine.version || "").replace(/^tumult\s+/i, "")} ready`
    : "⚠ Tumult is not ready. Run make demo again.";
  renderPair();
  updateRunControls();
}

function lessonOf(id) {
  return state.lessons.find((lesson) => lesson.id === id) || null;
}

function chosenPrediction() {
  const chosen = document.querySelector('input[name="prediction"]:checked');
  return chosen ? Number(chosen.value) : null;
}

function updateRunControls() {
  const lesson = state.selected;
  const busy = state.activeRunId || state.starting;
  const ready = state.status?.engine?.available && state.pair?.healthy;
  $("run-start").disabled =
    !lesson ||
    Boolean(lesson.locked) ||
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
      : state.pair && !state.pair.healthy
        ? `${state.pair.reason} Press Reset the lab, then run the lesson.`
        : "Predict first. The run breaks the pair on purpose and brings it back.";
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

function promises(scenario) {
  const items = [
    `RTO at most ${scenario.rto_target_s} s: the orders app takes orders again in time`,
  ];
  if (Number.isFinite(scenario.rpo_target_s))
    items.push(
      `RPO at most ${scenario.rpo_target_s} s: the data lost is at most that old`,
    );
  return items;
}

function selectLesson(lesson) {
  const scenario = state.scenarios.get(lesson.id);
  state.selected = lesson;
  renderLessonCards();
  // The run of another lesson goes out of sight, unless it is still going.
  if (state.run && state.run.scenario_id !== lesson.id && !isActive(state.run))
    $("run-panel").hidden = true;
  $("lesson-detail").hidden = false;
  $("lesson-title").textContent = lesson.title;
  $("lesson-description").textContent = lesson.description;
  $("lesson-teaches").textContent = lesson.teaches;
  $("lesson-length").textContent =
    `${Math.round(scenario.timeout_s / 60)} minutes at most`;
  $("lesson-system").textContent = `Tests ${scenario.system}`;
  $("lesson-rto").textContent = `RTO target ${scenario.rto_target_s} s`;
  $("lesson-rpo").textContent = Number.isFinite(scenario.rpo_target_s)
    ? `RPO target ${scenario.rpo_target_s} s`
    : "";
  $("lesson-steps").replaceChildren(
    ...scenario.steps.map((step) => node("li", stepWords(step))),
  );
  $("lesson-promises").replaceChildren(
    ...promises(scenario).map((text) => {
      const item = node("li");
      item.append(node("span", "blocking", "tag"), node("span", text));
      return item;
    }),
  );
  $("lesson-locked").hidden = !lesson.locked;
  $("lesson-locked").textContent = lesson.locked || "";
  renderPrediction(scenario, Boolean(lesson.locked));
  updateRunControls();
  $("lesson-title").scrollIntoView({ block: "nearest" });
}

function renderPhases(run) {
  const phases = lessonOf(run.scenario_id)?.phases || [];
  const active = isActive(run);
  const current = phases.findIndex((phase) => phase.id === run.phase);
  $("phase-track").replaceChildren(
    ...phases.map((phase, index) => {
      const item = node("li", phase.title);
      item.dataset.phase = phase.id;
      item.classList.toggle("done", !active || index < current);
      item.classList.toggle("current", active && index === current);
      return item;
    }),
  );
}

function renderRecovery(recovery) {
  const cards = [
    [
      "RTO",
      seconds(recovery?.rto_measured_s),
      `target ${seconds(recovery?.rto_target_s)}`,
    ],
    [
      "RPO",
      seconds(recovery?.rpo_measured_s),
      `target ${seconds(recovery?.rpo_target_s)}`,
    ],
  ];
  $("recovery").replaceChildren(
    ...cards.map(([label, value, detail]) => {
      const card = node("div", undefined, "metric");
      card.append(
        node("span", label, "metric-label"),
        node("strong", recovery ? value : "none", "metric-value"),
        node(
          "span",
          recovery ? detail : "Waiting for the journal",
          "metric-detail",
        ),
      );
      return card;
    }),
  );
}

function objectiveWords(objective) {
  const name =
    objective.id === "rto"
      ? "RTO"
      : objective.id === "rpo"
        ? "RPO"
        : objective.id;
  const bound = objective.operator === "lte" ? "at most" : objective.operator;
  const recovered = objective.recovered === false ? ", not recovered" : "";
  return `${name} ${bound} ${objective.threshold} s${recovered}`;
}

function renderObjectives(run) {
  const objectives = run.objectives || [];
  $("objectives-panel").hidden = !objectives.length;
  $("run-objectives").replaceChildren(
    ...objectives.map((objective) => {
      const item = node(
        "li",
        undefined,
        objective.state === "met" ? "pass" : "fail",
      );
      item.append(
        node("span", readable(objective.state), "tag"),
        node("span", objectiveWords(objective)),
        node("span", `Measured: ${seconds(objective.observed)}`, "small muted"),
      );
      return item;
    }),
  );
}

const readWords = {
  down: "The first read that failed: the RTO clock starts",
  up: "The first read that passed again: the RTO clock stops",
};

// Each step of the run and the two reads of the RTO clock, in seconds from
// the first step, as the journal timed them.
function renderTimeline(run) {
  const rows = Array.isArray(run.timeline) ? run.timeline : [];
  $("timeline-panel").hidden = !rows.length;
  $("run-timeline").replaceChildren(
    ...rows.map((row) => {
      const kind = { down: "fail", up: "pass" }[row.read] || "";
      const item = node("li", undefined, kind);
      item.append(
        node("span", `+${seconds(row.at_s)}`, "tag"),
        node(
          "span",
          row.read
            ? readWords[row.read]
            : `${stepWords(row.step || "")}, ${seconds(row.took_s)}`,
        ),
      );
      return item;
    }),
  );
}

// The targets the run missed, in plain words, and what an auditor reads.
function renderMisses(run) {
  const misses = Array.isArray(run.misses) ? run.misses : [];
  $("misses-panel").hidden = !misses.length;
  $("run-misses").replaceChildren(
    ...misses.map((text) => {
      const item = node("li", undefined, "fail");
      item.append(node("span", "missed", "tag"), node("span", text));
      return item;
    }),
  );
  $("auditor-panel").hidden = isActive(run) || !run.auditor;
  $("auditor-reading").textContent = run.auditor || "";
}

function renderPredictionResult(run) {
  const prediction = run.prediction;
  const judged = prediction && typeof prediction.right === "boolean";
  $("prediction-panel").hidden = !prediction;
  if (!prediction) return;
  const line = $("prediction-result");
  line.className = `question-result ${judged ? (prediction.right ? "pass" : "fail") : ""}`;
  // A run that ended with no journal keeps the answer for the next run.
  const waiting = isActive(run)
    ? "The answer comes when the run ends."
    : "This run gave no journal, so the answer waits for your next run.";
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
// links to the run and to the DR page of the orders app.
function renderKronika(run) {
  const kronika = run.kronika;
  const page = state.scenarios.get(run.scenario_id)?.dr_url;
  $("kronika-panel").hidden = !kronika;
  if (!kronika) return;
  const link = /^https?:\/\//.test(kronika.url || "") ? kronika.url : "";
  const saved = kronika.saved === true && Boolean(link);
  $("kronika-title").textContent = saved
    ? "Saved in Krönika"
    : "Not saved in Krönika";
  $("kronika-status").textContent = saved
    ? "Krönika keeps this run in the environment lab, under Tumult Learning Lab. Sign in there to read its steps, its RTO and RPO, and the DORA rows it counts for. The DR page shows every DR test of the orders app."
    : kronika.reason || "The lab could not ask Krönika for this run.";
  $("kronika-link").hidden = !saved;
  if (saved) $("kronika-link").href = link;
  else $("kronika-link").removeAttribute("href");
  const showPage = /^https?:\/\//.test(page || "");
  $("dr-link").hidden = !showPage;
  if (showPage) $("dr-link").href = page;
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
    ? `Tumult tests ${run.system}: an RTO target of ${run.rto_target_s} s and an RPO target of ${run.rpo_target_s} s. The numbers come when the run ends.`
    : `Run ${readable(run.status)}${run.finished_at ? ` · ${formatTime(run.finished_at, true)}` : ""}. Tumult status: ${run.native_status || "none"}.`;
  renderPhases(run);
  renderRecovery(run.recovery);
  renderTimeline(run);
  renderObjectives(run);
  renderMisses(run);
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
  $("run-stop").textContent = "Stopping and checking the database…";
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
    [state.status, state.pair] = await Promise.all([
      api("/status"),
      api("/pair"),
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
    $("orders-status").textContent = `Trying again: ${error.message}`;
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
    const [status, pair, lessons, scenarios] = await Promise.all([
      api("/status"),
      api("/pair"),
      api("/lessons"),
      api("/scenarios"),
    ]);
    state.status = status;
    state.pair = pair;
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
