// The DR lab: lessons that break the orders database of the lab pair and
// measure how it comes back. The learner predicts, runs the lesson, then
// reads the RTO and the RPO the run measured, the promises Tumult judged
// and the checks of the lesson. The lessons with no run have a panel each:
// the drill by hand (restore, record, the reviewer verifies, answer) and
// Read it like an auditor (plan the fix of the missed target, then read
// Krönika and answer). Every address is relative to the page, so the lab
// works under the path the labs shell gives it.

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
  drill: null,
  drilling: false,
  // Each lesson with no run, by id: "drill" or "plan" (api/read-lessons).
  readKinds: {},
  fix: null,
  planning: false,
};
// What the card of a lesson with no run says, by its kind.
const readCards = {
  drill: "By hand. No experiment runs.",
  plan: "Read in Krönika and plan a fix. Nothing runs.",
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
  updateDrillControls();
  updatePlanControls();
}

// Whether the lesson is the drill by hand: a lesson with no run that is
// no plan of a fix.
function isDrill(lesson) {
  return lesson?.kind === "read" && state.readKinds[lesson.id] !== "plan";
}

// Whether the lesson is the plan of a fix: Read it like an auditor.
function isPlan(lesson) {
  return lesson?.kind === "read" && state.readKinds[lesson.id] === "plan";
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
  // A lesson with no run of this lab is a drill by hand or a plan of a fix.
  document.querySelectorAll(".lesson-card").forEach((card) => {
    const line = card.querySelector(".lesson-kind");
    const kind = state.readKinds[card.dataset.lesson];
    if (line && readCards[kind]) line.textContent = readCards[kind];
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

// The drill by hand, from api/drill: what the lab clock measured, the
// record in Krönika, and the one next step of the learner.
const drillSteps = ["restore", "record", "review", "answer"];

function clock(ns) {
  return Number.isFinite(ns) ? formatTime(ns / 1e6) : "";
}

function metricCard(label, value, detail) {
  const card = node("div", undefined, "metric");
  card.append(
    node("span", label, "metric-label"),
    node("strong", value, "metric-value"),
    node("span", detail, "metric-detail"),
  );
  return card;
}

function renderRestored(restore) {
  $("drill-restored").hidden = !restore;
  $("drill-counted").hidden = !restore;
  if (!restore) return;
  const planned = state.drill.rto_target_s;
  $("drill-restored").replaceChildren(
    metricCard(
      "Restore",
      seconds(restore.restore_s),
      `started ${clock(restore.restore_started_at_ns)}`,
    ),
    metricCard("Count", seconds(restore.check_s), `${restore.orders} orders`),
    metricCard(
      "RTO",
      seconds(restore.rto_s),
      `planned ${planned} s: ${restore.met ? "met" : "missed"}`,
    ),
  );
  $("drill-counted").textContent = restore.newest_order_at
    ? `The backup holds ${restore.orders} orders. The newest was written at ${restore.newest_order_at}. A real restore of this backup loses the orders written after it. This restore went into ${restore.database}, so it lost nothing.`
    : "The backup holds no order.";
}

function recordStatus(drill) {
  const record = drill.record;
  if (!record)
    return drill.kronika
      ? "Your record comes here once you submit it."
      : "The record goes to Krönika. Start the demo stack with make demo.";
  switch (record.status) {
    case "draft":
      return "Krönika keeps a draft of your record. Select Record and submit again.";
    case "submitted":
      return `Submitted by ${record.entered_by || "learner"}. It waits for the reviewer: verify it in Krönika as reviewer.`;
    case "verified":
      return `Verified by ${record.reviewed_by}. ${record.sealed ? "Its seal and audit trail check out." : "Krönika checks its seal."} ${record.listed ? "The DR page of the orders app lists it." : "The DR page lists it in a moment."} The DORA view of Krönika reads it for Art. 12(2).`;
    case "rejected":
      return `Rejected by ${record.reviewed_by}${record.note ? `: ${record.note}` : ""}. Restore the backup again for a new drill.`;
    default:
      return "Krönika no longer has this record. Restore the backup again for a new drill.";
  }
}

function showLink(id, url) {
  const link = $(id);
  const ok = /^https?:\/\//.test(url || "");
  link.hidden = !ok;
  if (ok) link.href = url;
  else link.removeAttribute("href");
}

function updateDrillControls() {
  const drill = state.drill;
  const lesson = state.selected;
  if (!drill || !isDrill(lesson)) return;
  const locked = Boolean(lesson.locked);
  const busy = Boolean(state.drilling || state.activeRunId);
  const step = drill.step;
  $("drill-restore").disabled =
    locked || busy || !state.pair?.healthy || step === "review";
  $("drill-restore").textContent =
    state.drilling === "restore"
      ? "Restoring the backup…"
      : drill.restore
        ? "Restore again for a new drill"
        : "Restore the last backup";
  $("drill-restore-help").textContent = locked
    ? lesson.locked
    : state.activeRunId
      ? "A run is going on. Wait until it ends."
      : state.pair && !state.pair.healthy
        ? `${state.pair.reason} Press Reset the lab, then restore.`
        : step === "review"
          ? "Your record waits for the reviewer. Let the reviewer verify it first."
          : "";
  $("drill-record").disabled =
    locked || busy || step !== "record" || !drill.kronika;
  // Once the record is in Krönika, the form shows what it holds.
  for (const field of $("drill-form").elements)
    if (field.id !== "drill-record")
      field.disabled = $("drill-record").disabled;
  $("drill-record").textContent =
    state.drilling === "record" ? "Recording…" : "Record and submit";
  $("drill-record-help").textContent = !drill.kronika
    ? "The record goes to Krönika. Start the demo stack with make demo."
    : !drill.restore
      ? "Restore the backup first: the record holds its times."
      : step === "record"
        ? "The record names you, learner, as the one who entered it."
        : "";
}

function renderDrillSteps(step, locked) {
  const at = drillSteps.indexOf(step === "again" ? "restore" : step);
  drillSteps.forEach((name, index) => {
    const item = $(`drill-step-${name}`);
    item.classList.toggle("current", !locked && index === at);
    item.classList.toggle("done", !locked && index < at);
  });
}

// The questions open once the reviewer verified a record. They are drawn
// once, so a poll does not clear the choices of the learner.
function renderDrillQuestions(lesson, drill) {
  const container = $("drill-questions");
  if (drill.step !== "answer" && lesson.state !== "done") {
    container.dataset.lesson = "";
    container.replaceChildren(
      node(
        "p",
        "The questions open once the reviewer verified your record.",
        "small muted",
      ),
    );
    return;
  }
  if (container.dataset.lesson === lesson.id) return;
  container.dataset.lesson = lesson.id;
  renderReadLesson(container, lesson, {
    onAnswered: () =>
      refreshLessons()
        .then(renderDrill)
        .catch((error) => notice(error.message)),
  });
}

// After the drill: the next lesson, or all labs.
function renderDrillNext(lesson) {
  const button = $("drill-next");
  button.hidden = lesson.state !== "done";
  if (button.hidden) return;
  const index = state.lessons.findIndex((item) => item.id === lesson.id);
  const next = state.lessons[index + 1];
  button.textContent = next ? `Next lesson: ${next.title}` : "Back to all labs";
  button.onclick = () => {
    if (!next) window.location.href = "../";
    else selectLesson(lessonOf(next.id) || next);
  };
}

function renderDrill() {
  const drill = state.drill;
  const lesson = state.selected;
  if (!drill || !isDrill(lesson)) return;
  $("drill-database").textContent = drill.database;
  if (!$("drill-rto").value) $("drill-rto").value = String(drill.rto_target_s);
  $("drill-problem").hidden = !drill.problem;
  $("drill-problem").textContent = drill.problem || "";
  renderRestored(drill.restore);
  $("drill-record-status").textContent = recordStatus(drill);
  $("drill-review-how").hidden = drill.step !== "review";
  showLink(
    "drill-review-link",
    drill.step === "review" ? drill.record?.review_url : "",
  );
  showLink("drill-record-link", drill.record?.url);
  $("drill-auditor").hidden = !drill.auditor;
  $("drill-auditor-reading").textContent = drill.auditor || "";
  renderDrillSteps(drill.step, Boolean(lesson.locked));
  renderDrillQuestions(lesson, drill);
  renderDrillNext(lesson);
  updateDrillControls();
}

async function refreshDrill() {
  state.drill = await api("/drill");
  renderDrill();
}

function selectDrill(lesson) {
  state.selected = lesson;
  renderLessonCards();
  if (state.run && !isActive(state.run)) $("run-panel").hidden = true;
  $("lesson-detail").hidden = true;
  $("plan-panel").hidden = true;
  $("drill-panel").hidden = false;
  $("drill-title").textContent = lesson.title;
  $("drill-description").textContent = lesson.description;
  $("drill-teaches").textContent = lesson.teaches;
  $("drill-locked").hidden = !lesson.locked;
  $("drill-locked").textContent = lesson.locked || "";
  $("drill-questions").dataset.lesson = "";
  $("drill-title").scrollIntoView({ block: "nearest" });
  refreshDrill().catch((error) => notice(error.message));
}

// While the record waits for the reviewer, or for its seal and the DR
// page, the page asks again at each poll.
function drillWaits() {
  const drill = state.drill;
  if ($("drill-panel").hidden || !drill || state.drilling) return false;
  if (drill.step === "review") return true;
  return (
    drill.step === "answer" && !(drill.record?.sealed && drill.record?.listed)
  );
}

async function restoreDrill() {
  if ($("drill-restore").disabled) return;
  state.drilling = "restore";
  notice();
  updateDrillControls();
  try {
    state.drill = await api("/drill/restore", { method: "POST", body: {} });
    $("drill-findings").value = "";
    $("drill-action").value = "";
    await refreshLessons();
  } catch (error) {
    notice(error.message);
  } finally {
    state.drilling = false;
    renderDrill();
  }
}

async function recordDrill(event) {
  event.preventDefault();
  if ($("drill-record").disabled) return;
  const body = {
    rto_target_s: Number($("drill-rto").value),
    data_verified:
      document.querySelector('input[name="drill-data"]:checked')?.value ===
      "complete",
    findings: $("drill-findings").value.trim(),
    action: $("drill-action").value.trim(),
  };
  state.drilling = "record";
  notice();
  updateDrillControls();
  try {
    state.drill = await api("/drill/record", { method: "POST", body });
  } catch (error) {
    notice(error.message);
    // Krönika may keep a draft: the page shows where the drill stands.
    state.drill = await api("/drill").catch(() => state.drill);
  } finally {
    state.drilling = false;
    renderDrill();
  }
}

// Read it like an auditor, from api/plan: the run that missed its target,
// the plan of its fix in Krönika, then the pages to read and the questions.
const planWords = {
  fulfilled: "A verified record fulfilled the plan: the new test is done.",
  cancelled: "Someone cancelled the plan in Krönika. Plan the fix again.",
  lost: "Krönika no longer has the plan. Plan the fix again.",
};

function day(ns) {
  return new Date(ns / 1e6).toLocaleDateString();
}

function missedWords(fix) {
  const missed = fix.missed;
  if (!missed)
    return 'Run the lesson "A missed target" again: the plan fixes the target its run missed.';
  const when = missed.finished_at
    ? ` on ${formatTime(missed.finished_at, true)}`
    : "";
  return `The run of ${missed.title}${when} missed its target. ${missed.misses.join(" ")}`;
}

function planStatus(fix) {
  const plan = fix.plan;
  if (!fix.kronika)
    return "The plan goes to Krönika. Start the demo stack with make demo.";
  if (!plan)
    return "No plan yet. Pick the days to the due date, then plan the fix.";
  if (planWords[plan.status]) return planWords[plan.status];
  const listed = plan.listed
    ? "The DR page shows it as the plan that covers the orders app."
    : "The DR page shows it in a moment.";
  const overdue = plan.overdue
    ? " It is overdue: its due date passed with no record of the new test."
    : "";
  return `Planned in Krönika: ${plan.name}. Owner ${plan.owner}, due ${day(plan.due_at_ns)}. ${listed}${overdue}`;
}

function updatePlanControls() {
  const fix = state.fix;
  const lesson = state.selected;
  if (!fix || !isPlan(lesson)) return;
  const locked = Boolean(lesson.locked);
  const open = fix.step === "plan" && fix.kronika && Boolean(fix.missed);
  $("plan-make").disabled = locked || state.planning || !open;
  $("plan-days").disabled = $("plan-make").disabled;
  $("plan-make").textContent = state.planning ? "Planning…" : "Plan the fix";
  $("plan-help").textContent = locked
    ? lesson.locked
    : !fix.kronika
      ? "The plan goes to Krönika. Start the demo stack with make demo."
      : fix.step === "plan" && fix.missed
        ? "The plan names you, learner, as its owner."
        : "";
}

function renderPlanSteps(fix, locked) {
  const at = fix.step === "plan" ? 0 : 1;
  ["plan", "answer"].forEach((name, index) => {
    const item = $(`plan-step-${name}`);
    item.classList.toggle("current", !locked && index === at);
    item.classList.toggle("done", !locked && index < at);
  });
}

// The pages to read and the questions open once the plan is in Krönika.
// They are drawn once, so a new view does not clear the choices.
function renderPlanQuestions(lesson, fix) {
  const container = $("plan-questions");
  if (fix.step !== "answer" && lesson.state !== "done") {
    container.dataset.lesson = "";
    container.replaceChildren(
      node(
        "p",
        "The pages to read and the questions open once the plan is in Krönika.",
        "small muted",
      ),
    );
    return;
  }
  if (container.dataset.lesson === lesson.id) return;
  container.dataset.lesson = lesson.id;
  renderReadLesson(container, lesson, {
    onAnswered: () =>
      refreshLessons()
        .then(renderPlan)
        .catch((error) => notice(error.message)),
  });
}

// After the lesson: the next lesson, or all labs.
function renderPlanNext(lesson) {
  const button = $("plan-next");
  button.hidden = lesson.state !== "done";
  if (button.hidden) return;
  const index = state.lessons.findIndex((item) => item.id === lesson.id);
  const next = state.lessons[index + 1];
  button.textContent = next ? `Next lesson: ${next.title}` : "Back to all labs";
  button.onclick = () => {
    if (!next) window.location.href = "../";
    else selectLesson(lessonOf(next.id) || next);
  };
}

function renderPlan() {
  const fix = state.fix;
  const lesson = state.selected;
  if (!fix || !isPlan(lesson)) return;
  if (!$("plan-days").value)
    $("plan-days").value = String(fix.due_in_days.default);
  $("plan-days").min = String(fix.due_in_days.min);
  $("plan-days").max = String(fix.due_in_days.max);
  $("plan-problem").hidden = !fix.problem;
  $("plan-problem").textContent = fix.problem || "";
  $("plan-missed").textContent = missedWords(fix);
  showLink("plan-run-link", fix.missed?.url);
  $("plan-status").textContent = planStatus(fix);
  showLink("plan-link", fix.plan ? fix.plans_url : "");
  $("plan-auditor").hidden = !fix.auditor;
  $("plan-auditor-reading").textContent = fix.auditor || "";
  renderPlanSteps(fix, Boolean(lesson.locked));
  renderPlanQuestions(lesson, fix);
  renderPlanNext(lesson);
  updatePlanControls();
}

async function refreshPlan() {
  state.fix = await api("/plan");
  renderPlan();
}

function selectPlan(lesson) {
  state.selected = lesson;
  renderLessonCards();
  if (state.run && !isActive(state.run)) $("run-panel").hidden = true;
  $("lesson-detail").hidden = true;
  $("drill-panel").hidden = true;
  $("plan-panel").hidden = false;
  $("plan-title").textContent = lesson.title;
  $("plan-description").textContent = lesson.description;
  $("plan-teaches").textContent = lesson.teaches;
  $("plan-locked").hidden = !lesson.locked;
  $("plan-locked").textContent = lesson.locked || "";
  $("plan-questions").dataset.lesson = "";
  $("plan-title").scrollIntoView({ block: "nearest" });
  refreshPlan().catch((error) => notice(error.message));
}

async function makePlan(event) {
  event.preventDefault();
  if ($("plan-make").disabled) return;
  state.planning = true;
  notice();
  updatePlanControls();
  try {
    state.fix = await api("/plan", {
      method: "POST",
      body: { due_in_days: Number($("plan-days").value) },
    });
    await refreshLessons();
  } catch (error) {
    notice(error.message);
  } finally {
    state.planning = false;
    renderPlan();
  }
}

function selectLesson(lesson) {
  if (lesson.kind === "read") {
    if (isPlan(lesson)) selectPlan(lesson);
    else selectDrill(lesson);
    return;
  }
  $("drill-panel").hidden = true;
  $("plan-panel").hidden = true;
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
  renderSloCheck($("slo-check"), run);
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
    if (drillWaits()) await refreshDrill();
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
    const [status, pair, lessons, scenarios, readKinds] = await Promise.all([
      api("/status"),
      api("/pair"),
      api("/lessons"),
      api("/scenarios"),
      api("/read-lessons"),
    ]);
    state.readKinds = readKinds;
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
$("drill-restore").addEventListener("click", restoreDrill);
$("drill-form").addEventListener("submit", recordDrill);
$("plan-form").addEventListener("submit", makePlan);
$("refresh-history").addEventListener("click", () =>
  refreshHistory().catch((error) => notice(error.message)),
);
setUpReset();
initialize();
