// The Tour lab: lessons that call the tools of tumult-mcp, as an AI agent
// does. The last call asks the daemon for a run. A person approves it in
// Krönika, never this page, and the page follows the run until it ends.
// Every address is relative to the page, so the tour works under the path
// the labs shell gives it.

import {
  $,
  api,
  formatTime,
  node,
  notice,
  readable,
  withLabLink,
} from "./kit/shell.js";
import { setUpReset } from "./kit/reset.js";

const STEP_TITLES = {
  tumult_discover: "Discover",
  tumult_validate: "Validate",
  tumult_dry_run: "Dry run",
  tumult_submit_run: "Ask",
};
// `followed` is the run the page asked for last: its lesson and experiment,
// the steps and the request, and the last answer about it.
const state = {
  lessons: [],
  selected: null,
  status: null,
  running: false,
  followed: null,
};
// Where the page keeps the run it follows, so a reload finds it again.
const FOLLOWED = "tour-followed";
// How long the page waits before it asks again whether the one run of the
// shell is over.
const RECHECK_MS = 2000;
let recheck = null;
let nextLook = null;
// How the page follows a run: each look that finds nothing new waits longer,
// up to SLOWEST_MS. After QUIET_MS with nothing new, or MOST_ERRORS errors in
// a row, it stops and offers Look again.
const SLOWER = 1.3;
const SLOWEST_MS = 30000;
const QUIET_MS = 30 * 60 * 1000;
const MOST_ERRORS = 5;
const looks = { wait: RECHECK_MS, since: 0, errors: 0, stopped: "" };

function lookFresh() {
  Object.assign(looks, {
    wait: RECHECK_MS,
    since: Date.now(),
    errors: 0,
    stopped: "",
  });
}

function renderStatus(status) {
  state.status = status;
  const mcp = status.mcp || {};
  $("mcp-status").textContent = mcp.ready
    ? "✓ tumult-mcp ready, with the operator token of the labs"
    : `⚠ ${mcp.reason || "tumult-mcp is not ready."}`;
  $("kronika-status-line").textContent = status.kronika
    ? "✓ Each run is saved in Krönika, where you approve it"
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
  // A lesson of the tour from another page: it asks, which takes seconds.
  if (holder === "tour")
    return "The tour asks for a run on another page. Wait a moment.";
  return `The ${holder} is running an experiment. Wait until it ends, or stop it there.`;
}

// Whether the run the page asked for last has not ended yet.
function isFollowing() {
  return Boolean(state.followed) && !state.followed.answer?.done;
}

// What the run help says while the page follows a run.
function followingHelp(lesson) {
  return state.followed.lesson === lesson?.id
    ? "The run you asked for is not over yet. Follow it below."
    : "The run you asked for is not over yet. Select its lesson to follow it.";
}

function updateRunControls() {
  const lesson = state.selected;
  const busy = isFollowing() ? followingHelp(lesson) : busyHelp();
  $("run-start").disabled =
    !lesson?.steps.length ||
    !$("armed").checked ||
    state.running ||
    !state.status?.mcp?.ready ||
    Boolean(busy);
  $("run-start").textContent = state.running
    ? "Asking for the run…"
    : "Run the lesson";
  $("run-help").textContent =
    busy || "You approve the run in Krönika. It then takes up to a minute.";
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

// A share of the error budget as a percentage with two decimals, such as
// 0.02 %, as Krönika shows it.
function share(value) {
  return `${(value * 100).toFixed(2)} %`;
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
          : `Bad events: ${slo.bad_events}. Budget burned: ${share(slo.budget_burned)}.`;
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
  if (state.followed?.lesson === lesson.id) renderFollowed(lesson);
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

function renderSteps(steps) {
  $("result-steps").replaceChildren(
    ...steps.map((step) => {
      const item = node("li", undefined, step.ok ? "pass" : "fail");
      item.append(
        node("span", step.ok ? "Pass" : "Fail", "tag"),
        node("strong", ` ${step.title} · ${step.tool} `),
        node("span", step.said),
      );
      return item;
    }),
  );
}

// Who approves the run and where, while it waits for a person.
function renderApproval(request, waits) {
  $("approval-panel").hidden = !waits;
  if (!waits) return;
  const role = request.approver_role || "admin";
  $("approval-help").textContent = request.url
    ? `Sign in to Krönika as ${role}, open this link, and approve the run.`
    : `Sign in to Krönika as ${role}, open the page Approvals, and approve the run.`;
  $("approval-link").hidden = !request.url;
  if (request.url) $("approval-link").href = request.url;
  const until = request.expires_at_ns
    ? ` until ${formatTime(request.expires_at_ns / 1e6)}`
    : "";
  $("approval-until").textContent =
    `${request.asked_by || "The tour"} asked, and may not approve. The request waits in Krönika${until}. You may leave this page and come back.`;
}

function notAsPlanned(run) {
  if (run.rollback_failed)
    return `The run did not go as planned: its journal says ${run.status}, and its rollback failed.`;
  return `The run did not go as planned: its journal says ${run.status}, and the lesson expects ${run.expected}.`;
}

// The run the page asked for: the calls, then where the run stands, and
// how it went once it ended.
function renderFollowed(lesson) {
  const { steps, request, answer } = state.followed;
  const run = answer?.run || null;
  $("result-panel").hidden = false;
  renderSteps(steps);
  $("run-status").textContent = readable(
    run?.status || answer?.state || request.state,
  );
  $("run-said").hidden = false;
  $("run-said").textContent = answer?.said || "Looking for the run…";
  $("follow-actions").hidden = false;
  $("look-again").hidden = !looks.stopped;
  renderApproval(request, answer ? answer.waits : request.waits);
  // An admin settles a failed rollback on the page of the run.
  $("rollback-link").hidden =
    answer?.state !== "rollback_pending" || !request.url;
  if (request.url) $("rollback-link").href = request.url;
  $("run-verdict").hidden = !run;
  if (run)
    $("run-verdict").textContent = run.as_planned
      ? `The run went as planned: its journal says ${run.status}.`
      : notAsPlanned(run);
  renderRunSlos(run);
  renderKronika(answer?.kronika);
  $("result-links-panel").hidden = !run || !lesson.links.length;
  $("result-links").replaceChildren(...(run ? linkItems(lesson) : []));
  if (run) showNext($("next-lesson"), lesson);
  else $("next-lesson").hidden = true;
}

// The calls of a lesson that ended without a request, with the reason.
function renderRefused(steps) {
  $("result-panel").hidden = false;
  renderSteps(steps);
  $("run-status").textContent = "not asked for";
  for (const id of [
    "run-said",
    "approval-panel",
    "follow-actions",
    "run-verdict",
    "run-slos",
    "kronika-panel",
    "result-links-panel",
    "next-lesson",
  ])
    $(id).hidden = true;
}

function keepFollowed() {
  if (!state.followed) {
    window.sessionStorage.removeItem(FOLLOWED);
    return;
  }
  window.sessionStorage.setItem(FOLLOWED, JSON.stringify(state.followed));
}

function stopFollowing() {
  window.clearTimeout(nextLook);
  state.followed = null;
  keepFollowed();
}

// Why the page stops looking now, or "" to look again later.
function whyStop() {
  if (looks.errors >= MOST_ERRORS)
    return "The tour got no answer several times and stopped looking for the run.";
  if (Date.now() - looks.since >= QUIET_MS)
    return "Nothing changed for 30 minutes, so the tour stopped looking for the run.";
  return "";
}

// Ask where the run stands and show it. Look again until it ended, less often
// while nothing changes, and never without end.
async function look() {
  window.clearTimeout(nextLook);
  const followed = state.followed;
  if (!followed) return;
  const path = `/lessons/${followed.lesson}/runs/${followed.request.run_id}?experiment=${followed.experiment}`;
  const before = followed.answer?.state;
  try {
    followed.answer = await api(path);
    looks.errors = 0;
    if (followed.answer.state !== before) lookFresh();
    notice();
  } catch (error) {
    if (state.followed !== followed) return;
    notice(error.message);
    looks.errors += 1;
    // The daemon has no such run any more, as after make demo-reset.
    if (error.status === 404) {
      stopFollowing();
      $("result-panel").hidden = true;
      updateRunControls();
      return;
    }
  }
  if (state.followed !== followed) return;
  keepFollowed();
  if (isFollowing()) {
    looks.stopped = whyStop();
    if (looks.stopped) {
      notice(`${looks.stopped} Select Look again, or open it in Krönika.`);
    } else {
      nextLook = window.setTimeout(look, looks.wait);
      looks.wait = Math.min(looks.wait * SLOWER, SLOWEST_MS);
    }
  }
  if (state.selected?.id === followed.lesson) renderFollowed(state.selected);
  updateRunControls();
}

// A person came back to the page or asked: look now, and often again.
function lookNow() {
  if (!isFollowing()) return;
  lookFresh();
  look();
}

async function runLesson() {
  const lesson = state.selected;
  const chosen = document.querySelector('input[name="experiment"]:checked');
  if (!lesson || !chosen) return;
  state.running = true;
  stopFollowing();
  notice();
  updateRunControls();
  try {
    const { steps, request } = await api(`/lessons/${lesson.id}/runs`, {
      method: "POST",
      body: { experiment: chosen.value, armed: true },
    });
    if (request) {
      state.followed = {
        lesson: lesson.id,
        experiment: chosen.value,
        steps,
        request,
        answer: null,
      };
      lookFresh();
      await look();
    } else {
      renderRefused(steps);
    }
    $("result-title").scrollIntoView({ block: "nearest" });
  } catch (error) {
    notice(error.message);
  } finally {
    state.running = false;
    $("armed").checked = false;
    await refreshStatus();
  }
}

// Leave the run to Krönika, so the learner can ask for another one.
function leaveRequest() {
  stopFollowing();
  $("result-panel").hidden = true;
  updateRunControls();
}

// The run this page followed before a reload, or null.
function keptRun() {
  try {
    const kept = JSON.parse(window.sessionStorage.getItem(FOLLOWED));
    return kept?.request?.run_id && kept.lesson ? kept : null;
  } catch {
    return null;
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
    state.followed = keptRun();
    const last = state.lessons.find(
      (lesson) => lesson.id === state.followed?.lesson,
    );
    if (!last) stopFollowing();
    lookFresh();
    if (state.lessons.length) selectLesson(last || state.lessons[0]);
    if (isFollowing()) await look();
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
$("approval-leave").addEventListener("click", leaveRequest);
$("look-again").addEventListener("click", lookNow);
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) lookNow();
});
load();
setUpReset();
