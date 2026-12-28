#!/usr/bin/env bash
# signoz-api.sh
#
# What the scripts of this folder share to talk to SigNoz from version 0.157
# on. Source it after SIGNOZ_URL, SIGNOZ_EMAIL, SIGNOZ_PASSWORD (the last two
# exported) and RESPONSE, a file of your own for each answer. SIGNOZ_ORG_ID
# is only for a SigNoz with more than one organisation. No password and no
# token goes into an argument list of a process.
#
# Requirements: curl, python3.

# One request: ask METHOD PATH [curl option...]. Leaves the answer in
# $RESPONSE and prints the HTTP status, 000 when nothing answered.
ask() {
  local method="$1" path="$2"
  shift 2
  curl --silent --output "$RESPONSE" --write-out "%{http_code}" \
    --request "$method" "$@" "${SIGNOZ_URL}${path}" || true
}

# The value at a path of the JSON answer, such as `value data accessToken`.
# Fails when the answer is no JSON or has no such value: SigNoz answers a
# route it does not have with its web page and HTTP 200.
value() {
  python3 - "$RESPONSE" "$@" 2>/dev/null <<'PY'
import json, sys

found = json.load(open(sys.argv[1], encoding="utf-8"))
for key in sys.argv[2:]:
    found = found[int(key) if key.isdigit() else key]
if not isinstance(found, str) or not found:
    sys.exit(1)
print(found)
PY
}

# What SigNoz said, in one short line, for a message to a person.
answer() {
  python3 - "$RESPONSE" <<'PY'
import json, sys

text = open(sys.argv[1], encoding="utf-8", errors="replace").read()
if text.lstrip().startswith("<"):
    print("it answered with a web page")
    sys.exit()
try:
    text = json.loads(text)["error"]["message"]
except (ValueError, KeyError, TypeError):
    pass
print(" ".join(str(text).split())[:300] or "it gave no answer")
PY
}

# SigNoz names the organisation of an email address, and signs in to it.
sign_in() {
  local code email org="${SIGNOZ_ORG_ID:-}"
  if [[ -z "$org" ]]; then
    email="$(python3 -c 'import os, urllib.parse; print(urllib.parse.quote(os.environ["SIGNOZ_EMAIL"], safe=""))')"
    code="$(ask GET "/api/v2/sessions/context?email=${email}&ref=${SIGNOZ_URL}")"
    if [[ "$code" == 000 ]]; then
      echo "Nothing answers at ${SIGNOZ_URL}: SigNoz is not running there, or it is not ready yet." >&2
      return 1
    fi
    if ! org="$(value data orgs 0 id)"; then
      echo "SigNoz at ${SIGNOZ_URL} has no account ${SIGNOZ_EMAIL} (HTTP ${code}: $(answer))." >&2
      return 1
    fi
  fi
  code="$(SIGNOZ_ORG_ID="$org" python3 -c '
import json, os
print(json.dumps({"email": os.environ["SIGNOZ_EMAIL"], "password": os.environ["SIGNOZ_PASSWORD"], "orgId": os.environ["SIGNOZ_ORG_ID"]}))' \
    | ask POST /api/v2/sessions/email_password --header "Content-Type: application/json" --data-binary @-)"
  if ! value data accessToken; then
    echo "SigNoz at ${SIGNOZ_URL} refused the sign-in of ${SIGNOZ_EMAIL} (HTTP ${code}: $(answer))." >&2
    return 1
  fi
}

# ask METHOD PATH [curl option...] as the account that signed in: TOKEN holds
# what sign_in printed.
ask_signed_in() {
  local method="$1" path="$2"
  shift 2
  printf 'Authorization: Bearer %s\n' "$TOKEN" \
    | ask "$method" "$path" --header @- --header "Content-Type: application/json" "$@"
}
