// The Reset part of a lab page: what Reset does for the lab, and the button
// that sets the targets of the lab back. The labs shell answers api/reset
// next to the page. A lab alone answers 404 there: it has no reset, so its
// page keeps the part hidden. Any other error shows in the part, with no
// button. The page holds #reset-panel with #reset-help, the button
// #lab-reset and the line #reset-status.

import { $, api } from "./shell.js";

async function reset() {
  const button = $("lab-reset");
  button.disabled = true;
  button.textContent = "Resetting…";
  let said;
  try {
    said = (await api("/reset", { method: "POST", body: {} })).message;
  } catch (error) {
    said = error.message;
  } finally {
    button.disabled = false;
    button.textContent = "Reset the lab";
  }
  $("reset-status").textContent = said;
  $("reset-status").hidden = false;
}

// Say in the part why Reset is not there, when the labs shell failed.
function notReady(error) {
  $("lab-reset").hidden = true;
  $("reset-status").textContent =
    `Reset is not ready: ${error.message} Reload this page in a minute.`;
  $("reset-status").hidden = false;
  $("reset-panel").hidden = false;
}

export async function setUpReset() {
  let plan;
  try {
    plan = await api("/reset");
  } catch (error) {
    if (error.status !== 404) notReady(error);
    return;
  }
  $("reset-help").textContent = plan.help;
  $("lab-reset").hidden = !plan.calls;
  $("lab-reset").addEventListener("click", reset);
  $("reset-panel").hidden = false;
}
