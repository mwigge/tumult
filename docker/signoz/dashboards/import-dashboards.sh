#!/usr/bin/env bash
# import-dashboards.sh
#
# Imports the Tumult dashboards into SigNoz over its HTTP API.
#
# Usage:
#   ./import-dashboards.sh [SIGNOZ_URL]
#
# SIGNOZ_URL defaults to http://localhost:3301, the port of the observe
# bundle and of the demo. SigNoz reads no dashboard from a file by itself,
# so this runs once after the start.
#
# It signs in with SIGNOZ_EMAIL and SIGNOZ_PASSWORD. Without the two it uses
# the account that docker/docker-compose.observability.yml gives a new
# SigNoz. `make demo` passes the account it wrote to .env. SIGNOZ_ORG_ID is
# only for a SigNoz with more than one organisation. The script stores
# nothing and never prints the password.
#
# It uses the API of SigNoz from version 0.157 on: /api/v2/sessions to sign
# in and /api/v2/dashboards. SigNoz knows a dashboard by its name, so a
# second run adds no copy: a dashboard that is there stays as it is, with
# your changes. Delete it in SigNoz to import it again.
#
# Requirements: curl, python3.

set -euo pipefail

SIGNOZ_URL="${1:-http://localhost:3301}"
DASHBOARD_DIR="$(cd "$(dirname "$0")" && pwd)"
# LOCAL TESTING ONLY: the account of the observe bundle, not a secret.
export SIGNOZ_EMAIL="${SIGNOZ_EMAIL:-admin@tumult.local}"
export SIGNOZ_PASSWORD="${SIGNOZ_PASSWORD:-Tumult-local-1}"
RESPONSE="$(mktemp)"
trap 'rm -f "$RESPONSE"' EXIT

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

if ! TOKEN="$(sign_in)"; then
  echo "No dashboard was imported. Set SIGNOZ_EMAIL and SIGNOZ_PASSWORD to your account of this SigNoz (make demo keeps its account in .env), then run: make dashboards" >&2
  exit 1
fi

echo "Importing Tumult dashboards to SigNoz at: ${SIGNOZ_URL}"
echo ""

imported=0
kept=0
failed=0

for f in "${DASHBOARD_DIR}"/*.json; do
  name="$(basename "$f" .json)"
  printf "  Importing %-40s ... " "$name"
  # The token goes on stdin, so no argument list of a process holds it.
  code="$(printf 'Authorization: Bearer %s\n' "$TOKEN" \
    | ask POST /api/v2/dashboards --header @- --header "Content-Type: application/json" --data-binary "@${f}")"
  if [[ "$code" == 409 ]]; then
    echo "there already, kept"
    kept=$((kept + 1))
  elif [[ "$code" == 20[01] ]] && value data id >/dev/null; then
    echo "OK"
    imported=$((imported + 1))
  else
    echo "FAILED (HTTP ${code}: $(answer))"
    failed=$((failed + 1))
  fi
done

echo ""
echo "Done: ${imported} imported, ${kept} there already, ${failed} failed."

if [[ $failed -gt 0 ]]; then
  echo ""
  echo "Tip: if SigNoz is not ready yet, wait 30 s and run it again."
  exit 1
fi
