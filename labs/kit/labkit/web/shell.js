// Shared lab shell: request and render helpers, the lesson cards, a lesson
// with no run, and the tutor controls.
// A lab page imports this module from kit/shell.js, relative to the page.
// The tutor controls expect the settings dialog and the tutor form of the
// lab page. `api` asks the API next to the page, at `api/` under its path,
// so a lab works alone at `/` and under the path of the shell.

export const $ = (id) => document.getElementById(id);

const terminalStates = new Set([
  "completed",
  "complete",
  "failed",
  "stopped",
  "cancelled",
  "aborted",
  "error",
  "interrupted",
]);

export async function api(path, options = {}) {
  const response = await fetch(`api${path}`, {
    credentials: "same-origin",
    ...options,
    headers: { "Content-Type": "application/json", ...options.headers },
    ...(options.body !== undefined
      ? { body: JSON.stringify(options.body) }
      : {}),
  });
  const data = await response.json().catch(() => null);
  if (!response.ok) {
    const detail = data?.detail ?? data?.error ?? data?.message;
    const error = new Error(
      typeof detail === "string"
        ? detail
        : `The lab request failed (${response.status}). Please retry.`,
    );
    // The HTTP status, for a caller that tells a missing route apart.
    error.status = response.status;
    throw error;
  }
  return data;
}

export function node(tag, text, className) {
  const element = document.createElement(tag);
  if (text !== undefined) element.textContent = String(text);
  if (className) element.className = className;
  return element;
}

/** Say `message` above the lessons, and move there: the button that asked may
    be a page below. An empty message takes the notice away. */
export function notice(message = "") {
  $("notice").textContent = message;
  $("notice").hidden = !message;
  if (message) $("notice").scrollIntoView({ block: "center" });
}

export function formatTime(value, full = false) {
  const date = new Date(value);
  return Number.isNaN(date.getTime())
    ? ""
    : full
      ? date.toLocaleString()
      : date.toLocaleTimeString();
}

export function readable(value) {
  if (value === undefined || value === null) return "";
  if (typeof value === "object") return JSON.stringify(value);
  return String(value).replaceAll("_", " ");
}

export function isActive(run) {
  return !!run && !terminalStates.has(String(run.status).toLowerCase());
}

// Mark an item of the track of a run as done, current or to come. The
// colour shows it; a screen reader hears it: the current item is the
// current step, and a done item ends with the hidden words "(done)".
export function markStep(item, done, current) {
  item.classList.toggle("done", done);
  item.classList.toggle("current", current);
  if (current) item.setAttribute("aria-current", "step");
  else item.removeAttribute("aria-current");
  item.querySelector(".step-done")?.remove();
  if (done) item.append(node("span", " (done)", "visually-hidden step-done"));
}

// Draw the steps of a run in `track`, each `{ id, title }`. The step `at`
// runs now while the run is `active`; the steps before it are done, and
// every step is done once the run ended.
export function renderSteps(track, steps, at, active) {
  const current = steps.findIndex((step) => step.id === at);
  track.replaceChildren(
    ...steps.map((step, index) => {
      const item = node("li", step.title);
      item.dataset.phase = step.id;
      markStep(item, !active || index < current, active && index === current);
      return item;
    }),
  );
}

// The address of a run in Krönika, with the address of this page as `lab`,
// so the page of the run in Krönika links back to this lab.
export function withLabLink(url) {
  const link = new window.URL(url);
  link.searchParams.set(
    "lab",
    `${window.location.origin}${window.location.pathname}`,
  );
  return link.href;
}

// Whether the page runs in the labs shell, which answers `../api/labs`. A
// lab alone has no shell to go back to.
export async function inLabsShell() {
  try {
    const response = await fetch("../api/labs", {
      credentials: "same-origin",
    });
    // Read the body, so the request ends: a body left unread keeps it
    // open, and the page never goes quiet.
    await response.text();
    return response.ok;
  } catch {
    return false;
  }
}

// The progress of a lesson, as the lesson routes of the kit give it.
const lessonStates = {
  done: "Done",
  tried: "Tried",
  new: "Not started",
  locked: "Locked",
};

// Draw the lesson cards of a lab from `api/lessons`. Each card says how far
// the learner got; a lesson with no run says so, and a locked lesson says
// what to finish first. `onSelect` gets the lesson of a clicked card.
export function renderLessons(container, lessons, { selected, onSelect } = {}) {
  container.replaceChildren(
    ...lessons.map((lesson, index) => {
      const card = node("button", undefined, "scenario-card lesson-card");
      card.type = "button";
      card.dataset.lesson = lesson.id;
      card.dataset.state = lesson.state;
      card.setAttribute("aria-pressed", String(lesson.id === selected));
      const top = node("span", undefined, "lesson-top");
      top.append(
        node(
          "span",
          `LESSON ${String(index + 1).padStart(2, "0")}`,
          "scenario-number",
        ),
        node(
          "span",
          lessonStates[lesson.state] || readable(lesson.state),
          `tag lesson-state ${lesson.state}`,
        ),
      );
      card.append(
        top,
        node("strong", lesson.title),
        node("span", lesson.description),
      );
      if (lesson.kind === "read")
        card.append(
          node("span", "Read and answer. Nothing runs.", "lesson-kind"),
        );
      if (lesson.locked)
        card.append(node("span", lesson.locked, "lesson-needs"));
      card.addEventListener("click", () => onSelect?.(lesson));
      return card;
    }),
  );
}

function readingItem(item) {
  const entry = node("li");
  const link = /^https?:\/\//.test(item.url || "") ? item.url : "";
  if (link) {
    const anchor = node("a", `Open ${item.title} in Krönika`);
    anchor.href = link;
    anchor.target = "_blank";
    anchor.rel = "noopener noreferrer";
    entry.append(anchor, node("span", ` ${item.summary}`));
    return entry;
  }
  entry.append(node("strong", item.title), node("span", ` ${item.summary}`));
  if (item.page)
    entry.append(
      node(
        "span",
        " This stack has no Krönika. Start the demo stack with make demo.",
      ),
    );
  return entry;
}

function questionSet(question, locked) {
  const set = node("fieldset", undefined, "question");
  set.append(node("legend", question.prompt));
  question.choices.forEach((choice, place) => {
    const label = node("label", undefined, "arm-label");
    const input = node("input");
    input.type = "radio";
    input.name = `question-${question.id}`;
    input.value = String(place);
    input.required = true;
    input.disabled = locked;
    label.append(input, node("span", choice));
    set.append(label);
  });
  const result = node("p", undefined, "question-result");
  result.hidden = true;
  set.append(result);
  return { set, result };
}

function showAnswers(result, lines, summary) {
  for (const item of result.questions) {
    const line = lines.get(item.id);
    line.hidden = false;
    line.className = `question-result ${item.right ? "pass" : "fail"}`;
    line.replaceChildren(
      node("span", item.right ? "Right" : "Not yet", "tag"),
      ` ${item.explain}`,
    );
  }
  const right = result.questions.filter((item) => item.right).length;
  summary.textContent = result.done
    ? "Lesson done. Every answer is right."
    : `${right} of ${result.questions.length} answers are right. Change the others, then check again.`;
}

// Draw a lesson with no run: what to read, then its questions. The lab
// checks the answers; the lesson is done once each is right. `onAnswered`
// gets the answer of the lab, so the page can draw the cards again.
export function renderReadLesson(container, lesson, { onAnswered } = {}) {
  const locked = Boolean(lesson.locked);
  const reading = node("ul", undefined, "reading-list");
  reading.append(...lesson.reading.map(readingItem));
  const form = node("form", undefined, "questions");
  const lines = new Map();
  for (const question of lesson.questions) {
    const { set, result } = questionSet(question, locked);
    lines.set(question.id, result);
    form.append(set);
  }
  const check = node("button", "Check my answers", "button primary");
  check.type = "submit";
  check.disabled = locked;
  const summary = node("p", lesson.locked || "", "answer-summary");
  summary.setAttribute("role", "status");
  form.append(check, summary);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const answers = Object.fromEntries(
      lesson.questions.map((question) => [
        question.id,
        Number(form.elements[`question-${question.id}`].value),
      ]),
    );
    check.disabled = true;
    try {
      const result = await api(
        `/lessons/${encodeURIComponent(lesson.id)}/answers`,
        { method: "POST", body: { answers } },
      );
      showAnswers(result, lines, summary);
      onAnswered?.(result);
    } catch (error) {
      summary.textContent = error.message;
    } finally {
      check.disabled = false;
    }
  });
  container.replaceChildren(
    node("h3", "Read"),
    reading,
    node("h3", "Answer"),
    form,
  );
}

// The tag of each result of `tumult slo check`, and its colour.
const sloResults = {
  met: ["Met", "pass"],
  missed: ["Missed", "fail"],
  nothing_to_judge: ["Nothing to judge", ""],
};

// Draw the check of a run against the SLO of the lab target into
// `container`: the result in plain words and the command that gave it. A
// run with no check hides it; a run that goes on says when it comes. The
// result line has the class slo-result and the advice line slo-advice, so
// a check can name each one.
export function renderSloCheck(container, run) {
  const check = run?.slo_check;
  const active = isActive(run);
  container.hidden = !check && !active;
  if (container.hidden) return;
  const [tag, colour] = check
    ? sloResults[check.result] || ["Not checked", ""]
    : ["Wait", ""];
  const line = node(
    "p",
    undefined,
    `question-result slo-result ${colour}`.trim(),
  );
  line.append(
    node("span", tag, "tag"),
    ` ${check ? check.words : "The lab checks the run against the SLO when it ends."}`,
  );
  const parts = [
    node("h4", check?.slo ? `The SLO ${check.slo}` : "The SLO"),
    node(
      "p",
      "Each probe sample of the run is one event of the SLO. A run lasts minutes and an SLO weeks, so this says what the run did to the SLO.",
      "small muted",
    ),
    line,
  ];
  if (check?.band) {
    // The test advice of the events of this run alone, as the check says it.
    const advice = node("p", undefined, "question-result slo-advice");
    advice.append(
      node("span", check.band, "tag"),
      ` Test advice of this run alone: ${check.reason}`,
    );
    parts.push(advice);
  }
  if (check?.command) {
    const command = node("p", "The command: ", "small muted");
    command.append(node("code", check.command));
    parts.push(command);
  }
  container.replaceChildren(...parts);
}

// Wire the AI settings dialog and the tutor form. `currentRun` returns the
// run the learner looks at, so the tutor can explain it.
export function createTutor({ currentRun }) {
  const tutor = { provider: undefined, asking: false };

  function renderProvider(provider = {}) {
    tutor.provider = provider;
    $("provider-status").textContent = provider.configured
      ? `Configured · ${readable(provider.provider)} / ${provider.model}`
      : "Optional · connect a model in AI settings";
  }

  function providerHelp() {
    const local = $("provider").value === "ollama";
    $("api-key").required = !local;
    $("provider-help").textContent = local
      ? "Local Ollama usually needs no key. Enter the name of an installed model. The lab uses the Ollama address configured by its operator."
      : "Enter a model ID available to your account and an API key. Requests may incur provider charges.";
    $("api-key").placeholder = local
      ? "Optional for local Ollama"
      : "Paste your provider API key";
  }

  function openSettings() {
    $("settings-error").hidden = true;
    $("api-key").value = "";
    $("provider").value = tutor.provider?.provider || "openai";
    $("model").value =
      tutor.provider?.model ||
      tutor.provider?.defaults?.[$("provider").value] ||
      "";
    providerHelp();
    $("settings-dialog").showModal();
  }

  async function saveSettings(event) {
    event.preventDefault();
    $("settings-save").disabled = true;
    $("settings-error").hidden = true;
    const body = {
      provider: $("provider").value,
      model: $("model").value.trim(),
      api_key: $("api-key").value.trim(),
    };
    $("api-key").value = "";
    try {
      renderProvider(await api("/settings", { method: "POST", body }));
      $("settings-dialog").close();
    } catch (error) {
      $("settings-error").textContent = error.message;
      $("settings-error").hidden = false;
    } finally {
      $("settings-save").disabled = false;
    }
  }

  async function disconnect() {
    $("settings-clear").disabled = true;
    try {
      renderProvider(await api("/settings", { method: "DELETE" }));
      $("api-key").value = "";
      $("settings-dialog").close();
    } catch (error) {
      $("settings-error").textContent = error.message;
      $("settings-error").hidden = false;
    } finally {
      $("settings-clear").disabled = false;
    }
  }

  async function askTutor(event) {
    event.preventDefault();
    const q = $("tutor-question").value.trim();
    if (!q || tutor.asking) return;
    if (!tutor.provider?.configured) {
      openSettings();
      return;
    }
    tutor.asking = true;
    $("tutor-submit").disabled = true;
    $("tutor-submit").textContent = "Thinking…";
    $("tutor-answer").hidden = false;
    $("tutor-answer").textContent = "Your tutor is reviewing the question…";
    const run = currentRun();
    try {
      const answer = await api("/ask", {
        method: "POST",
        body: { q, ...(run ? { run_id: run.id } : {}) },
      });
      $("tutor-answer").textContent = answer.answer;
    } catch (error) {
      $("tutor-answer").textContent =
        `Couldn’t reach your tutor: ${error.message}`;
    } finally {
      tutor.asking = false;
      $("tutor-submit").disabled = false;
      $("tutor-submit").textContent = "Ask tutor";
    }
  }

  $("settings-open").addEventListener("click", openSettings);
  $("settings-close").addEventListener("click", () =>
    $("settings-dialog").close(),
  );
  $("settings-dialog").addEventListener("close", () => {
    $("api-key").value = "";
  });
  $("provider").addEventListener("change", () => {
    $("model").value = tutor.provider?.defaults?.[$("provider").value] || "";
    $("api-key").value = "";
    providerHelp();
  });
  $("settings-form").addEventListener("submit", saveSettings);
  $("settings-clear").addEventListener("click", disconnect);
  $("tutor-form").addEventListener("submit", askTutor);
  document.querySelectorAll("[data-question]").forEach((button) =>
    button.addEventListener("click", () => {
      $("tutor-question").value = button.dataset.question;
      $("tutor-question").focus();
    }),
  );

  return { renderProvider };
}
