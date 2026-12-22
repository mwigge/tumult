// The Tour lab: lessons that call the tools of tumult-mcp, as an AI agent
// does, and link each run to Krönika. Every address is relative to the
// page, so the tour works under the path the labs shell gives it.

import { $, api, node, notice, withLabLink } from "./kit/shell.js";
import { setUpReset } from "./kit/reset.js";

const STEP_TITLES = {
  tumult_discover: "Discover",
  tumult_validate: "Validate",
  tumult_run_experiment: "Run",
};
const state = { lessons: [], selected: null, status: null, running: false };
// How long the page waits before it asks again whether the one run of the
// shell is over.
const RECHECK_MS = 2000;
let recheck = null;

function renderStatus(status) {
  state.status = status;
  const mcp = status.mcp || {};
  $("mcp-status").textContent = mcp.ready
    ? "✓ tumult-mcp ready, with the operator token of the labs"
    : `⚠ ${mcp.reason || "tumult-mcp is not ready."}`;
  $("kronika-status-line").textContent = status.kronika
    ? "✓ Each run is saved in Krönika"
    : "⚠ This stack has no Krönika, so the runs are not saved there.";
  updateRunControls();
  // While a run holds the shell, ask again until it is over.
  window.clearTimeout(recheck);
  if (status.running && !state.running)
    recheck = window.setTimeout(refreshStatus, RECHECK_MS);
}

// What the run help says while another run holds the shell, or null.
function busyHelp() {
  const holder = state.status?.running;
  if (!holder || state.running) return null;
  // A lesson of the tour from another page, or from before a reload: its
  // result shows there, and the run is in Krönika once it ends.
  if (holder === "tour")
    return "The tour is running a lesson. Wait until it ends. Its run is then at the top of Experiments in Krönika.";
  return `The ${holder} is running an experiment. Wait until it ends, or stop it there.`;
}

function updateRunControls() {
  const lesson = state.selected;
  const busy = busyHelp();
  $("run-start").disabled =
    !lesson?.steps.length ||
    !$("armed").checked ||
    state.running ||
    !state.status?.mcp?.ready ||
    Boolean(busy);
  $("run-start").textContent = state.running
    ? "Running the lesson…"
    : "Run the lesson";
  $("run-help").textContent =
    busy || "A run takes up to a minute. One run at a time, in any lab.";
}

function nextLesson(lesson) {
  const index = state.lessons.findIndex((item) => item.id === lesson.id);
  return state.lessons[index + 1] || null;
}

// The one next step: the next lesson, or back to the labs after the last.
function showNext(button, lesson) {
  const next = nextLesson(lesson);
  button.hidden = false;
  button.textContent = next ? `Next lesson: ${next.title}` : "Back to all labs";
  button.onclick = () => {
    if (next) selectLesson(next);
    else window.location.href = "../";
  };
}

function renderLessons() {
  $("lessons").replaceChildren(
    ...state.lessons.map((lesson, index) => {
      const button = node("button", undefined, "scenario-card");
      button.type = "button";
      button.dataset.lesson = lesson.id;
      button.setAttribute(
        "aria-pressed",
        String(lesson.id === state.selected?.id),
      );
      button.append(
        node(
          "span",
          `LESSON ${String(index + 1).padStart(2, "0")}`,
          "scenario-number",
        ),
        node("strong", lesson.title),
        node("span", lesson.summary),
      );
      button.addEventListener("click", () => selectLesson(lesson));
      return button;
    }),
  );
}

function renderExperiments(lesson) {
  $("experiments").replaceChildren(
    ...lesson.experiments.map((experiment, index) => {
      const label = node("label", undefined, "arm-label");
      const input = node("input");
      input.type = "radio";
      input.name = "experiment";
      input.value = experiment.id;
      input.checked = index === 0;
      label.append(
        input,
        node("span", `${experiment.title}. ${experiment.summary}`),
      );
      return label;
    }),
  );
}

// An address of Krönika that opens in a new tab.
function anchor(text, url) {
  const link = node("a", text);
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  return link;
}

// The links of a lesson, each with what the learner finds there.
function linkItems(lesson) {
  return lesson.links.map((link) => {
    const item = node("li");
    if (link.url) {
      item.append(
        anchor(`Open ${link.title} in Krönika`, link.url),
        node("span", ` ${link.summary}`),
      );
    } else {
      item.append(
        node(
          "span",
          `${link.title}: this stack has no Krönika. Start the demo stack with make demo.`,
        ),
      );
    }
    return item;
  });
}

function renderLinks(lesson) {
  $("lesson-links").replaceChildren(...linkItems(lesson));
  showNext($("lesson-next"), lesson);
}

// The bands of the test advice under which a lesson runs its test.
const TESTED = new Set(["room", "care"]);

// One line per SLO: its band as a word, the reason, what to do and its page.
function adviceItems(answer) {
  if (!answer.advice.length)
    return [node("li", answer.reason || "Krönika gave no test advice.")];
  return answer.advice.map((item) => {
    const kind = item.band ? (TESTED.has(item.band) ? "pass" : "fail") : "";
    const line = node("li", undefined, kind);
    line.append(
      node("span", item.band || "no band", "tag"),
      node("strong", item.name),
      node("span", `${item.reason || ""} ${item.decision}`.trim()),
      anchor("Open the SLO in Krönika", item.url),
    );
    return line;
  });
}

// The test advice of the SLOs of a lesson, read from Krönika when the
// lesson opens, so the learner decides before the run.
async function renderAdvice(lesson) {
  const panel = $("lesson-advice-panel");
  panel.hidden = !lesson.advice?.length;
  if (panel.hidden) return;
  $("lesson-why").textContent = lesson.why;
  $("lesson-advice").replaceChildren(
    node("li", "Reading the test advice in Krönika…"),
  );
  try {
    const answer = await api(`/lessons/${lesson.id}/advice`);
    if (state.selected?.id === lesson.id)
      $("lesson-advice").replaceChildren(...adviceItems(answer));
  } catch (error) {
    $("lesson-advice").replaceChildren(
      node(
        "li",
        `The Tour could not read the test advice: ${error.message}. Reload the page.`,
      ),
    );
  }
}

// A share of the error budget as a percentage, such as 0.02 %.
function share(value) {
  return `${Number((value * 100).toFixed(4))} %`;
}

// What the run cost each SLO it named, with the band at its start.
function renderRunSlos(run) {
  const slos = run?.slos || [];
  $("run-slos").hidden = !slos.length;
  $("run-slos").replaceChildren(
    ...slos.map((slo) => {
      const line = node("li");
      const cost =
        slo.budget_burned === null || slo.budget_burned === undefined
          ? "The run read no event of it, so it burned no budget it could count."
          : `${slo.bad_events} of ${slo.valid_events} events bad, budget burned ${share(slo.budget_burned)}.`;
      line.append(
        node("span", slo.band_at_start || "no band", "tag"),
        node("strong", slo.id),
        node(
          "span",
          slo.band_at_start
            ? `Band at start: ${slo.band_at_start}. ${cost}`
            : `The run kept no band at its start. ${cost}`,
        ),
      );
      return line;
    }),
  );
}

function selectLesson(lesson) {
  state.selected = lesson;
  renderLessons();
  $("lesson-detail").hidden = false;
  $("result-panel").hidden = true;
  $("lesson-title").textContent = lesson.title;
  $("lesson-summary").textContent = lesson.summary;
  $("lesson-learn").replaceChildren(
    ...lesson.learn.map((line) => node("li", line)),
  );
  const runs = lesson.steps.length > 0;
  renderAdvice(lesson);
  $("lesson-steps-panel").hidden = !runs;
  $("lesson-links-panel").hidden = runs;
  if (runs) {
    $("lesson-steps").replaceChildren(
      ...lesson.steps.map((tool) =>
        node("li", `${STEP_TITLES[tool] || tool} · ${tool}`),
      ),
    );
    renderExperiments(lesson);
    $("armed").checked = false;
  } else {
    renderLinks(lesson);
  }
  updateRunControls();
  $("lesson-title").scrollIntoView({ block: "nearest" });
}

function renderKronika(kronika) {
  $("kronika-panel").hidden = !kronika;
  if (!kronika) return;
  const link = /^https?:\/\//.test(kronika.url || "") ? kronika.url : "";
  const saved = kronika.saved === true && Boolean(link);
  $("kronika-title").textContent = saved
    ? "Saved in Krönika"
    : "Not saved in Krönika";
  $("kronika-status").textContent = saved
    ? "Krönika keeps this run in the environment demo, under Demo Firm. Sign in there as admin, with the password that make demo wrote to .env, to read its steps, its journal and its traces."
    : kronika.reason || "The tour could not ask Krönika for this run.";
  $("kronika-link").hidden = !saved;
  if (saved) $("kronika-link").href = withLabLink(link);
  else $("kronika-link").removeAttribute("href");
}

function renderResult(lesson, result) {
  $("result-panel").hidden = false;
  $("result-steps").replaceChildren(
    ...result.steps.map((step) => {
      const item = node("li", undefined, step.ok ? "pass" : "fail");
      item.append(
        node("span", step.ok ? "Pass" : "Fail", "tag"),
        node("strong", ` ${step.title} · ${step.tool} `),
        node("span", step.said),
      );
      return item;
    }),
  );
  const run = result.run;
  $("run-status").textContent = run ? run.status : "stopped";
  $("run-verdict").hidden = !run;
  if (run)
    $("run-verdict").textContent = run.as_planned
      ? `The run went as planned: its journal says ${run.status}.`
      : `The run did not go as planned: its journal says ${run.status}, and the lesson expects ${run.expected}.`;
  renderRunSlos(run);
  renderKronika(result.kronika);
  $("result-links-panel").hidden = !run || !lesson.links.length;
  $("result-links").replaceChildren(...(run ? linkItems(lesson) : []));
  if (run) showNext($("next-lesson"), lesson);
  else $("next-lesson").hidden = true;
  $("result-title").scrollIntoView({ block: "nearest" });
}

async function runLesson() {
  const lesson = state.selected;
  const chosen = document.querySelector('input[name="experiment"]:checked');
  if (!lesson || !chosen) return;
  state.running = true;
  notice();
  updateRunControls();
  try {
    const result = await api(`/lessons/${lesson.id}/runs`, {
      method: "POST",
      body: { experiment: chosen.value, armed: true },
    });
    renderResult(lesson, result);
  } catch (error) {
    notice(error.message);
  } finally {
    state.running = false;
    $("armed").checked = false;
    await refreshStatus();
  }
}

async function refreshStatus() {
  try {
    renderStatus(await api("/status"));
  } catch (error) {
    notice(error.message);
    updateRunControls();
  }
}

async function load() {
  try {
    const [status, lessons] = await Promise.all([
      api("/status"),
      api("/lessons"),
    ]);
    state.lessons = lessons.lessons;
    renderLessons();
    renderStatus(status);
    if (state.lessons.length) selectLesson(state.lessons[0]);
  } catch (error) {
    $("lessons").replaceChildren(
      node(
        "p",
        "The tour did not answer. Reload the page. If it still does not answer, run make demo again.",
        "muted",
      ),
    );
    notice(error.message);
  }
}

$("armed").addEventListener("change", updateRunControls);
$("run-start").addEventListener("click", runLesson);
load();
setUpReset();
