// The home page of the labs shell: the tour as the one first step, one card
// per lab, Krönika where the runs are saved, and the lab that has the one
// run of the shell. Every address is relative to the page, so the shell
// works under any path.

import { $, api, node, notice } from "./shell.js";
import { setUpSignIn } from "./sign-in.js";

function labCard(lab, action) {
  const card = node("a", undefined, "scenario-card");
  card.href = lab.path;
  card.append(
    node("strong", lab.title),
    node("span", lab.summary),
    node("span", action, "scenario-number"),
  );
  return card;
}

function kronikaCard(url) {
  if (!url)
    return node(
      "p",
      "This stack has no Krönika, so the runs of the labs are kept in each lab only.",
      "muted",
    );
  const card = node("a", undefined, "scenario-card");
  card.href = url;
  card.target = "_blank";
  card.rel = "noopener noreferrer";
  card.append(
    node("strong", "Krönika, the web UI of Tumult"),
    node(
      "span",
      "Every run of the tour and the labs is saved here, with its steps, its journal and its traces.",
    ),
    node("span", "Open Krönika", "scenario-number"),
  );
  return card;
}

function renderLabs(shell) {
  const start = shell.labs.filter((lab) => lab.start);
  const others = shell.labs.filter((lab) => !lab.start);
  $("tour").replaceChildren(
    ...(start.length
      ? start.map((lab) => labCard(lab, "Take the tour"))
      : [node("p", "This stack has no tour. Pick a lab below.", "muted")]),
  );
  $("labs").replaceChildren(
    ...others.map((lab) => labCard(lab, "Open the lab")),
  );
  $("kronika").replaceChildren(kronikaCard(shell.kronika));
}

async function load() {
  try {
    const shell = await api("/labs");
    renderLabs(shell);
    $("running").textContent = shell.running
      ? `The ${shell.running} is running an experiment. Open it to follow the run.`
      : "";
    $("running").hidden = !shell.running;
  } catch (error) {
    $("tour").replaceChildren(
      node(
        "p",
        "The labs did not answer. Reload the page. If they still do not answer, run make demo again.",
        "muted",
      ),
    );
    $("labs").replaceChildren();
    $("kronika").replaceChildren();
    notice(error.message);
  }
}

load();
setUpSignIn("api/sign-in");
