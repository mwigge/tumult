// The Reset part of a lab page: what Reset does for the lab, and the button
// that sets the targets of the lab back. The labs shell answers api/reset
// next to the page. A lab alone has no reset, so its page keeps the part
// hidden. The page holds #reset-panel with #reset-help, the button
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

export async function setUpReset() {
  let plan;
  try {
    plan = await api("/reset");
  } catch {
    // A lab alone answers 404 here: it has no reset, and the part stays hidden.
    return;
  }
  $("reset-help").textContent = plan.help;
  $("lab-reset").hidden = !plan.calls;
  $("lab-reset").addEventListener("click", reset);
  $("reset-panel").hidden = false;
}
