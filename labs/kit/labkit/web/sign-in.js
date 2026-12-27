// How a person signs in to Krönika, in each place of the page that names who
// with data-sign-in="admin", or data-sign-in="learner admin" for a choice.
// The labs shell answers at `address`. It gives the password while it is the
// known one of a new demo. Else the page says where the password is, and
// never holds it. A lab alone answers 404 there: it has no Krönika to sign
// in to, so its page keeps the places as they are.

import { node } from "./shell.js";

function line(names, password) {
  const people = names.flatMap((name, place) =>
    place ? [" or ", node("code", name)] : [node("code", name)],
  );
  if (password)
    return [
      "Sign in to Krönika as ",
      ...people,
      " with the password ",
      node("code", password),
      ".",
    ];
  return [
    "Sign in to Krönika as ",
    ...people,
    ". The password is the value of DEMO_PASSWORD in the file .env of Tumult, unless you changed it in Krönika.",
  ];
}

export async function setUpSignIn(address = "../api/sign-in") {
  let password = null;
  try {
    const response = await fetch(address, { credentials: "same-origin" });
    const said = await response.text();
    if (response.status === 404) return;
    password = JSON.parse(said).password;
  } catch {
    // The shell gave no answer the page can read: say where the password is.
  }
  for (const place of document.querySelectorAll("[data-sign-in]")) {
    place.replaceChildren(...line(place.dataset.signIn.split(" "), password));
    place.hidden = false;
  }
}
