// The resilience lab: lessons that combine the targets of the other labs.
// The learner predicts, runs the lesson, then reads the numbers of the run:
// for a failover the RTO and the RPO, the failed checkouts of each window of
// the load and what the outage cost the SLO; for a slow payment provider the
// p95 of each window and how the shop paid; for the GameDay the run sheet
// first, then the score of the day, each run and the windows of the shared
// load. Then the promises Tumult judged and the checks of the lesson. The
// fifth lesson runs nothing: the learner reads the evidence of the lessons
// in Krönika and answers its questions. The sixth offers two tests: the
// learner reads the test advice of the SLO in Krönika and picks the test
// it allows. Every address is relative to the page, so the lab works under
// the path the labs shell gives it.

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
  targets: null,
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

function percent(share) {
  if (!Number.isFinite(share)) return "none";
  const value = share * 100;
  return `${value < 1 ? value.toFixed(2) : value.toFixed(1)} %`;
}

function stepWords(name) {
  const text = name.replaceAll("-", " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function ms(value) {
  return Number.isFinite(value) ? `${Math.round(value)} ms` : "none";
}

// A failover lesson (kind dr), or one of a slow payment provider (chaos).
// A run kept from before the lessons had kinds is a failover.
function isFailover(item) {
  return (item?.kind || "dr") === "dr";
}

// The GameDay lesson: a shared load, and runs one after the other.
function isGameDay(item) {
  return item?.kind === "gameday";
}

// A check of the checkout with no fault: the small test of the advice.
function isCheck(item) {
  return item?.kind === "performance";
}

// A lesson of the test advice: the learner picks one of its tests.
function hasTests(scenario) {
  return Array.isArray(scenario?.tests);
}

// The plan of a run: of the test it picked in a lesson of the test advice,
// else of its lesson.
function planOf(run) {
  const scenario = state.scenarios.get(run.scenario_id);
  const choice = run.prediction?.choice;
  return hasTests(scenario) && Number.isInteger(choice)
    ? scenario.tests[choice]
    : scenario;
}

function users(count) {
  return `${count} ${count === 1 ? "user" : "users"}`;
}

// A band of the test advice in words: none is an SLO with no band.
function bandWords(bands) {
  return bands.map((band) => (band === "none" ? "no band" : band)).join(", ");
}

// A run of the GameDay by its title, without the words every title starts with.
function runWords(title) {
  const text = (title || "").replace(/^lab resilience (gameday )?/, "");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function score(value) {
  return Number.isFinite(value) ? value.toFixed(2) : "not measured";
}

// A promise of the load in plain words, by the metric it reads.
const promiseWords = {
  "load.latency_p95_ms": (bound) => `p95 at most ${bound} ms`,
  "load.error_rate": (bound) => `Failed checkouts at most ${bound * 100} %`,
};

function promiseOf(item) {
  const words = promiseWords[item.metric];
  return words ? words(item.threshold) : `${item.id} at most ${item.threshold}`;
}

// What the shop says it calls now.
function shopWords(shop) {
  if (shop.calls_orders)
    return `✓ The shop runs build ${shop.build} and calls the orders app`;
  if (shop.calls_payment)
    return `✓ The shop runs build ${shop.build} and pays at the payment provider`;
  return `✓ The shop runs build ${shop.build}, alone`;
}

// What the shop, the pair, the orders app and the payment provider say
// now, one line each.
function renderTargets() {
  const targets = state.targets || {};
  const shop = targets.shop || {};
  const primary = targets.primary || {};
  const standby = targets.standby || {};
  const orders = targets.orders || {};
  const payment = targets.payment || {};
  $("shop-status").textContent = !shop.answers
    ? `⚠ The shop does not answer: ${shop.error || "not known"}. Press Reset the lab.`
    : shopWords(shop);
  $("payment-status").textContent = !payment.answers
    ? `⚠ The payment provider does not answer: ${payment.error || "not known"}. Press Reset the lab.`
    : payment.fault
      ? `The payment provider runs the fault ${payment.fault}`
      : "✓ The payment provider answers, with no fault";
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
  renderTargets();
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
  const ready = state.status?.engine?.available && state.targets?.healthy;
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
      : state.targets && !state.targets.healthy
        ? `${state.targets.reason} Press Reset the lab, then run the lesson.`
        : runHelp(state.scenarios.get(lesson?.id));
}

function runHelp(scenario) {
  if (hasTests(scenario))
    return "Read the test advice of the SLO in Krönika, then pick a test. The lab starts only a test the advice allows.";
  if (isGameDay(scenario))
    return "Read the run sheet and forecast first. The day slows the payment provider and fails the database over under load on purpose, and puts both back.";
  return isFailover(scenario)
    ? "Predict first. The run breaks the pair under load on purpose and brings it back."
    : "Predict first. The run slows the payment provider under load on purpose and ends the fault after.";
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
  if (isGameDay(scenario)) return dayPromises(scenario);
  if (hasTests(scenario))
    return [
      `Checkouts work, read by the SLO ${scenario.slo.id}: at most 0.5 % of the checkouts of the probe fail`,
      ...scenario.objectives.map(promiseOf),
    ];
  if (!isFailover(scenario)) return scenario.objectives.map(promiseOf);
  const items = [
    `RTO at most ${scenario.rto_target_s} s: the checkouts work again in time`,
  ];
  if (Number.isFinite(scenario.rpo_target_s))
    items.push(
      `RPO at most ${scenario.rpo_target_s} s: the data lost is at most that old`,
    );
  items.push(
    `Back to normal: the checkouts work after the failover, read by the SLO ${scenario.slo.id}`,
  );
  return items;
}

// The promises of the GameDay: the bar of the day, then the promises of
// each run.
function dayPromises(scenario) {
  const [slow, failover] = scenario.runs;
  return [
    `The day: both runs run, and the score is ${scenario.scoring.bar.toFixed(2)} or more, so tumult gameday run exits 0`,
    `${runWords(slow.title)}: every checkout works while the provider is slow`,
    `${runWords(failover.title)}: RTO at most ${failover.rto_target_s} s, RPO at most ${failover.rpo_target_s} s, and back to normal`,
  ];
}

// What each run of the day tests, may break and stops on, and who does what.
function renderRunSheet(scenario) {
  const day = isGameDay(scenario);
  $("run-sheet").hidden = !day;
  $("predict-title").textContent = day
    ? "Forecast the failover"
    : "Predict first";
  $("predict-note").hidden = !day;
  if (!day) return;
  $("run-sheet-runs").replaceChildren(
    ...scenario.runs.map((run, place) => {
      const part = node("div", undefined, "run-sheet-run");
      const list = node("ul", undefined, "check-list");
      list.append(
        sheetLine("Hypothesis", run.hypothesis),
        sheetLine("Blast radius", run.blast_radius),
        ...run.abort.map((guard) =>
          sheetLine(
            "Abort",
            `Tumult stops the run when its probe ${guard.probe} fails ${guard.times} times in a row (${guard.name}). You may stop the day at any time.`,
          ),
        ),
      );
      part.append(node("h5", `Run ${place + 1}: ${runWords(run.title)}`), list);
      return part;
    }),
  );
  $("run-sheet-roles").replaceChildren(
    ...scenario.roles.map((role) => sheetLine(readable(role.role), role.who)),
  );
}

// A lesson of the test advice: the SLO page to read, and each test with
// the bands of the advice that allow it.
function renderAdvice(scenario) {
  const tests = hasTests(scenario);
  $("advice-panel").hidden = !tests;
  if (!tests) return;
  $("predict-title").textContent = "Pick the test the advice allows";
  const link = /^https?:\/\//.test(scenario.slo_url || "");
  $("slo-link").hidden = !link;
  if (link) $("slo-link").href = scenario.slo_url;
  $("advice-tests").replaceChildren(
    ...scenario.tests.map((test, place) =>
      sheetLine(
        `Test ${place + 1}`,
        `${scenario.predict.choices[place]}. Allowed in: ${bandWords(test.bands)}.`,
      ),
    ),
  );
}

function sheetLine(label, text) {
  const item = node("li");
  item.append(node("span", label, "tag"), node("span", text || "none"));
  return item;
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

// A lesson that runs nothing: the pages of Krönika to read, and its
// questions. The lab checks the answers.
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
  state.selected = lesson;
  renderLessonCards();
  // The run of another lesson goes out of sight, unless it is still going.
  if (state.run && state.run.scenario_id !== lesson.id && !isActive(state.run))
    $("run-panel").hidden = true;
  if (lesson.kind === "read") {
    selectReadLesson(lesson);
    return;
  }
  const scenario = state.scenarios.get(lesson.id);
  $("read-detail").hidden = true;
  $("lesson-detail").hidden = false;
  $("lesson-title").textContent = lesson.title;
  $("lesson-description").textContent = lesson.description;
  $("lesson-teaches").textContent = lesson.teaches;
  $("lesson-length").textContent =
    `${Math.round(scenario.timeout_s / 60)} minutes at most`;
  $("lesson-load").textContent = isGameDay(scenario)
    ? `${scenario.users} users for ${scenario.seconds} s, shared by ${scenario.runs.length} runs`
    : hasTests(scenario)
      ? scenario.tests
          .map((test) => `${users(test.users)} for ${test.seconds} s`)
          .join(", or ")
      : `${scenario.users} users for ${scenario.seconds} s`;
  $("lesson-rto").textContent =
    isFailover(scenario) || isGameDay(scenario)
      ? `RTO target ${scenario.rto_target_s} s`
      : `Shop build ${scenario.build}`;
  $("lesson-rpo").textContent = Number.isFinite(scenario.rpo_target_s)
    ? `RPO target ${scenario.rpo_target_s} s`
    : "";
  $("lesson-slo").textContent = scenario.slo
    ? `SLO ${percent(scenario.slo.target)} over ${scenario.slo.window_days} days`
    : isGameDay(scenario)
      ? `Bar ${scenario.scoring.bar.toFixed(2)}`
      : "";
  $("lesson-steps").replaceChildren(
    ...scenario.steps.map((step) =>
      node("li", isGameDay(scenario) ? runWords(step) : stepWords(step)),
    ),
  );
  renderRunSheet(scenario);
  renderAdvice(scenario);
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

function metricCard(label, value, detail) {
  const card = node("div", undefined, "metric");
  card.append(
    node("span", label, "metric-label"),
    node("strong", value, "metric-value"),
    node("span", detail, "metric-detail"),
  );
  return card;
}

// The p95 the run promises, from the plan of its lesson or of the test it
// picked; none for a run with no promise of a p95.
function promisedP95(run) {
  return (planOf(run)?.objectives || []).find(
    (item) => item.metric === "load.latency_p95_ms",
  )?.threshold;
}

// The numbers of the load of a slow payment provider: the p95 against its
// promise and against the first window, before the fault, the failed
// checkouts and the checkouts a second.
function renderLoadNumbers(run) {
  const load = run.load;
  const first = Array.isArray(run.windows) ? run.windows[0] : null;
  const waiting = "Waiting for the journal";
  $("recovery").replaceChildren(
    metricCard(
      "p95",
      load ? ms(load.p95_ms) : "none",
      !load
        ? waiting
        : Number.isFinite(promisedP95(run))
          ? `promise ${promisedP95(run)} ms`
          : "no promise of a p95",
    ),
    metricCard(
      "Before the fault",
      first ? ms(first.p95_ms) : "none",
      first ? "the p95 of the first window" : waiting,
    ),
    metricCard(
      "Failed checkouts",
      load ? percent(load.error_rate) : "none",
      load ? `of ${load.requests} checkouts` : waiting,
    ),
    metricCard(
      "Checkouts a second",
      load && Number.isFinite(load.rps) ? String(Math.round(load.rps)) : "none",
      load ? "over the whole load" : waiting,
    ),
  );
}

// The numbers of a GameDay: its score against the bar, its load impact, and
// the RTO and the RPO of its failover run.
function renderDayNumbers(run) {
  const day = run.gameday;
  const recovery = run.recovery;
  const waiting = "Waiting for the journal";
  $("recovery").replaceChildren(
    metricCard(
      "Score",
      day ? score(day.score) : "none",
      day ? `the bar is ${day.bar.toFixed(2)}` : waiting,
    ),
    metricCard(
      "Load impact",
      day ? score(day.load_impact) : "none",
      day ? "the share of the checkouts of the day that worked" : waiting,
    ),
    metricCard(
      "RTO",
      recovery ? seconds(recovery.rto_measured_s) : "none",
      recovery ? `target ${seconds(recovery.rto_target_s)}` : waiting,
    ),
    metricCard(
      "RPO",
      recovery ? seconds(recovery.rpo_measured_s) : "none",
      recovery ? `target ${seconds(recovery.rpo_target_s)}` : waiting,
    ),
  );
}

// The RTO and the RPO next to their targets, and what the outage cost the
// SLO: the share of the error budget and the downtime handled as fast as
// in the run.
function renderRecovery(run) {
  if (isGameDay(run)) {
    renderDayNumbers(run);
    return;
  }
  if (!isFailover(run)) {
    renderLoadNumbers(run);
    return;
  }
  const recovery = run.recovery;
  const slo = run.slo;
  const waiting = "Waiting for the journal";
  const projected = slo?.rts?.projected_downtime_s;
  $("recovery").replaceChildren(
    metricCard(
      "RTO",
      recovery ? seconds(recovery.rto_measured_s) : "none",
      recovery ? `target ${seconds(recovery.rto_target_s)}` : waiting,
    ),
    metricCard(
      "RPO",
      recovery ? seconds(recovery.rpo_measured_s) : "none",
      recovery ? `target ${seconds(recovery.rpo_target_s)}` : waiting,
    ),
    metricCard(
      "Error budget",
      slo ? percent((slo.budget_burned_pct ?? NaN) / 100) : "none",
      slo
        ? `of ${slo.budget_minutes} minutes in ${slo.window_days} days`
        : waiting,
    ),
    metricCard(
      "Downtime handled",
      Number.isFinite(projected)
        ? `${(projected / 60).toFixed(0)} min`
        : "none",
      slo?.rts ? "detect, act and recover; the limit is 2 h" : waiting,
    ),
  );
}

// One bar for each window of the load: its p95, as high as the highest
// window or the promise. A window over the promise is marked.
function renderLatencyWindows(windows, promise) {
  const length = windows[0].seconds || 2;
  const values = windows.map((window) => window.p95_ms || 0);
  const highest = Math.max(1, promise || 0, ...values);
  $("windows-title").textContent = "The p95 of each window";
  $("windows-key").className = "window-key over";
  $("windows-key-text").textContent = Number.isFinite(promise)
    ? `A window whose p95 is over the promise of ${promise} ms.`
    : "The run promises no p95, so no window is over a promise.";
  $("windows-chart").replaceChildren(
    ...windows.map((window, place) => {
      const bar = node("span", undefined, "window-bar");
      bar.style.height = `${Math.max(1, (values[place] / highest) * 100)}%`;
      if (promise && values[place] > promise) bar.classList.add("over");
      bar.title = `${window.at_s} s: p95 ${ms(values[place])} of ${window.requests} checkouts`;
      return bar;
    }),
  );
  const last = windows.at(-1);
  $("windows-axis").replaceChildren(
    node("span", "0 s"),
    node("span", `${Math.round(last.at_s + (last.seconds || length))} s`),
  );
  const over = values.filter((value) => promise && value > promise);
  $("windows-caption").textContent =
    `${windows.length} windows of ${Math.round(length)} s; ${over.length} over the promise. The top is ${ms(highest)}.`;
  $("windows-chart").setAttribute(
    "aria-label",
    `p95 of ${windows.length} windows: first ${ms(values[0])}, highest ${ms(Math.max(...values))}, last ${ms(values.at(-1))}; ${over.length} over the promise of ${promise} ms.`,
  );
}

// One bar for each window of the shared load of a GameDay: the share of the
// checkouts that failed, in the colour of the run the window saw. The
// windows belong to the day: no run has windows of its own.
function renderDayWindows(windows) {
  const length = windows[0].seconds || 2;
  $("windows-title").textContent = "Failed checkouts in each window of the day";
  $("windows-key").className = "window-key run-2";
  $("windows-key-text").textContent =
    "A window of run 2, the failover. The windows of run 1 are teal, and those after the runs grey: the load runs to the end of its plan.";
  $("windows-chart").replaceChildren(
    ...windows.map((window) => {
      const share = window.error_rate || 0;
      const bar = node("span", undefined, "window-bar");
      bar.style.height = `${Math.max(1, share * 100)}%`;
      bar.classList.add(window.run ? `run-${window.run}` : "no-run");
      bar.title = `${window.at_s} s, ${window.run ? `run ${window.run}` : "after the runs"}: ${percent(share)} of ${window.requests} checkouts failed`;
      return bar;
    }),
  );
  const last = windows.at(-1);
  $("windows-axis").replaceChildren(
    node("span", "0 s"),
    node("span", `${Math.round(last.at_s + (last.seconds || length))} s`),
  );
  const count = (number) =>
    windows.filter((window) => window.run === number).length;
  const failed = windows.filter((window) => window.error_rate > 0);
  $("windows-caption").textContent =
    `${windows.length} windows of ${Math.round(length)} s: ${count(1)} in run 1, ${count(2)} in run 2, ${count(null)} after; ${failed.length} with failed checkouts.`;
  $("windows-chart").setAttribute(
    "aria-label",
    `Failed checkouts in ${windows.length} windows of the day: ${count(1)} in run 1, ${count(2)} in run 2; ${failed.length} windows had failed checkouts, the worst ${percent(Math.max(...windows.map((window) => window.error_rate || 0)))}.`,
  );
}

// One bar for each window of the load: the share of the checkouts that
// failed. The windows that saw the outage are marked. For a slow payment
// provider, the p95 of each window instead.
function renderWindows(run) {
  const windows = Array.isArray(run.windows) ? run.windows : [];
  $("windows-panel").hidden = !windows.length;
  if (!windows.length) return;
  if (isGameDay(run)) {
    renderDayWindows(windows);
    return;
  }
  if (!isFailover(run)) {
    renderLatencyWindows(windows, promisedP95(run));
    return;
  }
  $("windows-title").textContent = "Failed checkouts in each window";
  $("windows-key").className = "window-key outage";
  $("windows-key-text").textContent =
    "A window that saw the outage, from the first checkout that failed to the first that worked again.";
  const length = windows[0].seconds || 2;
  $("windows-chart").replaceChildren(
    ...windows.map((window) => {
      const share = window.error_rate || 0;
      const bar = node("span", undefined, "window-bar");
      bar.style.height = `${Math.max(1, share * 100)}%`;
      if (window.in_outage) bar.classList.add("outage");
      bar.title = `${window.at_s} s: ${percent(share)} of ${window.requests} checkouts failed`;
      return bar;
    }),
  );
  const last = windows.at(-1);
  $("windows-axis").replaceChildren(
    node("span", "0 s"),
    node("span", `${Math.round(last.at_s + (last.seconds || length))} s`),
  );
  const hit = windows.filter((window) => window.in_outage);
  const failed = hit.filter((window) => window.error_rate > 0);
  $("windows-caption").textContent =
    `${windows.length} windows of ${Math.round(length)} s; ${hit.length} saw the outage, ${failed.length} of them with failed checkouts. The top is all of them.`;
  $("windows-chart").setAttribute(
    "aria-label",
    `Failed checkouts in ${windows.length} windows: ${hit.length} windows saw the outage, the worst had ${percent(Math.max(...windows.map((window) => window.error_rate || 0)))} failed.`,
  );
}

function renderSlo(run) {
  const slo = run.slo;
  $("slo-panel").hidden = isActive(run) || !slo;
  if (!slo) return;
  $("slo-title").textContent =
    `What the outage cost the SLO ${slo.id} (${percent(slo.target)} over ${slo.window_days} days)`;
  $("slo-budget").textContent = slo.budget_words;
  $("slo-rts").textContent = slo.rts_words;
}

function scoreLine(label, value, detail) {
  const item = node("li");
  item.append(
    node("span", score(value), "tag"),
    node("span", label),
    node("span", detail, "small muted"),
  );
  return item;
}

// The score of a GameDay, each of its parts with its weight, and why
// tumult gameday run exited as it did.
function renderScore(run) {
  const day = run.gameday;
  $("score-panel").hidden = isActive(run) || !day;
  if (!day) return;
  $("score-title").textContent = `The score of the day: ${score(day.score)}`;
  $("score-parts").replaceChildren(
    scoreLine("Pass rate", day.pass_rate, "the runs that passed; weight 0.30"),
    scoreLine(
      "Recovery",
      day.recovery,
      "the runs that came back within their RTO; weight 0.25",
    ),
    scoreLine(
      "Load impact",
      day.load_impact,
      "the checkouts of the shared load that worked; weight 0.25",
    ),
    scoreLine(
      "Compliance",
      day.compliance,
      "the articles of the runs that completed; weight 0.20",
    ),
  );
  $("score-words").textContent = day.words;
}

// What a step of a run of the day said, in plain words.
const printedWords = {
  "how-the-shop-paid": (text) =>
    text === "fallback"
      ? "The shop answered with its fallback while the provider was slow."
      : "The shop waited for each payment.",
  "orders-app-writes-to-the-standby": (text) =>
    `After the failover the orders app writes to ${text}.`,
};

// The forecast of the run sheet against what the failover run measured.
function forecastWords(forecast, recovery) {
  const words = [
    `Your forecast: ${forecast.rationale.replace(/^Run sheet forecast: /, "")}.`,
  ];
  const delta = forecast.recovery_delta_s;
  if (Number.isFinite(delta) && Number.isFinite(recovery?.rto_measured_s))
    words.push(
      `Tumult measured an RTO of ${seconds(recovery.rto_measured_s)}: ${seconds(Math.abs(delta))} ${delta > 0 ? "slower" : "faster"} than you forecast.`,
    );
  if (forecast.accuracy === 1)
    words.push(
      `The run measured the outcome you forecast: ${forecast.expected_outcome}.`,
    );
  if (forecast.accuracy === 0)
    words.push(
      `The run did not measure the outcome you forecast: ${forecast.expected_outcome}.`,
    );
  return words.join(" ");
}

// Each run of the day: its verdict, its time in the day, its promises, what
// its steps said and, for the failover, the forecast it was judged on.
function renderDayRuns(run) {
  const runs = Array.isArray(run.runs) ? run.runs : [];
  $("runs-panel").hidden = !runs.length;
  $("day-runs").replaceChildren(
    ...runs.map((item) => {
      const row = node(
        "li",
        undefined,
        item.status === "completed" ? "pass" : "fail",
      );
      const detail = node("ul", undefined, "check-list");
      detail.append(
        ...item.objectives.map((objective) =>
          sheetLine(readable(objective.state), objectiveWords(objective)),
        ),
        ...Object.entries(item.printed)
          .filter(([name]) => name in printedWords)
          .map(([name, text]) => sheetLine("Step", printedWords[name](text))),
      );
      if (item.forecast)
        detail.append(
          sheetLine("Forecast", forecastWords(item.forecast, item.recovery)),
        );
      row.append(
        node("span", readable(item.status), "tag"),
        node(
          "span",
          `Run ${item.number}: ${runWords(item.title)}, from ${seconds(item.from_s)} to ${seconds(item.to_s)} of the day, ${item.own_load ? "with" : "with no"} load of its own`,
        ),
        detail,
      );
      return row;
    }),
  );
}

function objectiveWords(objective) {
  if (objective.metric in promiseWords) return promiseOf(objective);
  const names = { rto: "RTO", rpo: "RPO" };
  const name = names[objective.id] || stepWords(objective.id || "");
  const bound =
    { lte: "at most", gte: "at least" }[objective.operator] ||
    objective.operator;
  const recovered = objective.recovered === false ? ", not recovered" : "";
  const unit = objective.id in names ? " s" : "";
  return `${name} ${bound} ${objective.threshold}${unit}${recovered}`;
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
        node(
          "span",
          `Measured: ${objective.observed ?? "none"}`,
          "small muted",
        ),
      );
      return item;
    }),
  );
}

const readWords = {
  down: "The first checkout that failed: the RTO clock starts",
  up: "The first checkout that worked again: the RTO clock stops",
};

// Each step of the run and the two reads of the RTO clock, in seconds from
// the first step, as the journal timed them.
function renderTimeline(run) {
  const rows = Array.isArray(run.timeline) ? run.timeline : [];
  $("timeline-panel").hidden = !rows.length;
  $("timeline-help").textContent = isFailover(run)
    ? "The RTO runs from the first checkout that failed to the first that worked again. The RPO is the newest marker the run wrote, minus the newest marker the standby holds."
    : "Each step of the run, in seconds from the first: when the payment provider got slow, and when the lab read how the shop paid.";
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

// The test advice of the SLO when the run started, as the lab read it from
// Krönika, for a run of a lesson of the test advice.
function renderRunAdvice(run) {
  const advice = run.advice;
  $("run-advice").hidden = !advice;
  if (!advice) return;
  const said = advice.band
    ? `Krönika gave the band ${advice.band}: ${advice.reason}`
    : advice.read
      ? `Krönika gave no band: ${advice.reason}`
      : `The lab could not read the advice: ${advice.reason}`;
  $("run-advice").replaceChildren(
    node("span", advice.band || "no band", "tag"),
    ` The test advice when the run started. ${said}`,
  );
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
    hasTests(state.scenarios.get(run.scenario_id))
      ? ` You picked: ${prediction.chosen}. `
      : ` You predicted: ${prediction.chosen}. `,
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
// links to the run and to the DR page of the shop.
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
  const kept = isGameDay(run)
    ? "Krönika keeps each run of the day in the environment lab, under Tumult Learning Lab, and the GameDay with its score as a campaign of the CLI in the environment lab. Sign in there to read the GameDays page and the DORA rows each run counts for."
    : isFailover(run)
      ? "Krönika keeps this run in the environment lab, under Tumult Learning Lab. Sign in there to read its windows, its SLO budget and the DORA rows it counts for. The DR page shows every DR test of the shop."
      : run.advice
        ? "Krönika keeps this run in the environment lab, under Tumult Learning Lab, with what it cost the SLO. Open the DORA view, then Art. 25, and find the run under Checkout, lab-0001."
        : "Krönika keeps this run in the environment lab, under Tumult Learning Lab. Sign in there to read its windows and the DORA rows it counts for.";
  $("kronika-status").textContent = saved
    ? kept
    : kronika.reason || "The lab could not ask Krönika for this run.";
  $("kronika-link").hidden = !saved;
  $("kronika-link").textContent = isGameDay(run)
    ? "Open the first run in Krönika"
    : "Open the run in Krönika";
  if (saved) $("kronika-link").href = link;
  else $("kronika-link").removeAttribute("href");
  const showPage = /^https?:\/\//.test(page || "");
  $("dr-link").hidden = !showPage;
  if (showPage) $("dr-link").href = page;
  // A lesson of the test advice: find the run under Art. 25 of the DORA view.
  const dora = state.scenarios.get(run.scenario_id)?.dora_url;
  const showDora = saved && /^https?:\/\//.test(dora || "");
  $("dora-link").hidden = !showDora;
  if (showDora) $("dora-link").href = dora;
  renderGameDayLinks(kronika);
}

// The GameDay in Krönika, and each run of the day, for a GameDay.
function renderGameDayLinks(kronika) {
  const day = kronika.gameday;
  const dayLink = day?.saved && /^https?:\/\//.test(day.url || "");
  $("gameday-link").hidden = !dayLink;
  if (dayLink) $("gameday-link").href = day.url;
  const runs = Array.isArray(kronika.runs) ? kronika.runs : [];
  $("kronika-runs").hidden = !runs.length;
  $("kronika-runs").replaceChildren(
    ...runs.map((item, place) => {
      const row = node("li");
      if (item.saved && /^https?:\/\//.test(item.url || "")) {
        const link = node("a", `Run ${place + 1} in Krönika`);
        link.href = item.url;
        link.target = "_blank";
        link.rel = "noopener noreferrer";
        row.append(link);
      } else {
        row.append(`Run ${place + 1}: ${item.reason || "not saved"}`);
      }
      return row;
    }),
  );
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
  const doing = isGameDay(run)
    ? "runs a slow third party, then a failover of the database, under it"
    : isFailover(run)
      ? `fails the database over: an RTO target of ${run.rto_target_s} s and an RPO target of ${run.rpo_target_s} s`
      : isCheck(run)
        ? `checks it with no fault, on build ${run.build} of the shop`
        : `slows the payment provider, on build ${run.build} of the shop`;
  $("run-description").textContent = active
    ? `Tumult puts ${run.users} users on the checkout for ${run.seconds} s and ${doing}. The numbers come when the run ends.`
    : `Run ${readable(run.status)}${run.finished_at ? ` · ${formatTime(run.finished_at, true)}` : ""}. Tumult status: ${run.native_status || "none"}${Number.isInteger(run.exit_code) ? `, exit code ${run.exit_code}` : ""}.`;
  $("checks-help").textContent = isGameDay(run)
    ? "Each check reads one fact of the journal of the GameDay: of the day, or of one run as run.1 and run.2. exit_code is the exit code of tumult gameday run."
    : "Each check of the lesson reads one fact from the Tumult journal of this run.";
  renderRunAdvice(run);
  renderPhases(run);
  renderRecovery(run);
  renderWindows(run);
  renderScore(run);
  renderDayRuns(run);
  renderSlo(run);
  renderSloCheck($("slo-check"), run);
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
  $("run-stop").textContent = "Stopping and putting the targets back…";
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
    [state.status, state.targets] = await Promise.all([
      api("/status"),
      api("/targets"),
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
    const [status, targets, lessons, scenarios] = await Promise.all([
      api("/status"),
      api("/targets"),
      api("/lessons"),
      api("/scenarios"),
    ]);
    state.status = status;
    state.targets = targets;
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
