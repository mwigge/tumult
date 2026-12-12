// The home page of the labs shell: one card per lab, and the lab that has
// the one run of the shell. Every address is relative to the page, so the
// shell works under any path.

import { $, api, node, notice } from "./shell.js";

function labCard(lab) {
  const card = node("a", undefined, "scenario-card");
  card.href = lab.path;
  card.append(
    node("strong", lab.title),
    node("span", lab.summary),
    node("span", "Open the lab", "scenario-number"),
  );
  return card;
}

async function load() {
  try {
    const shell = await api("/labs");
    $("labs").replaceChildren(...shell.labs.map(labCard));
    $("running").textContent = shell.running
      ? `The ${shell.running} is running an experiment. Open it to follow the run.`
      : "";
    $("running").hidden = !shell.running;
  } catch (error) {
    $("labs").replaceChildren(
      node(
        "p",
        "The labs did not answer. Reload the page. If they still do not answer, run make demo again.",
        "muted",
      ),
    );
    notice(error.message);
  }
}

load();
