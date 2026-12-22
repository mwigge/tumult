#!/usr/bin/env bash
# import-dashboards.sh
#
# Imports all Tumult SigNoz dashboards via the SigNoz HTTP API.
#
# Usage:
#   SIGNOZ_EMAIL=you@example.com SIGNOZ_PASSWORD=yourpassword \
#     ./import-dashboards.sh [SIGNOZ_URL]
#
# SIGNOZ_URL defaults to http://localhost:3301 (the Tumult observability
# stack port). SigNoz has no file-based provisioning, so run this once after
# the stack is up and you made your SigNoz account.
#
# With SIGNOZ_EMAIL and SIGNOZ_PASSWORD set, the script signs in first and
# sends the session token. The SigNoz of the lab (0.87) needs this. It signs
# in with POST /api/v1/login, and uses POST /api/v2/sessions/email_password
# of newer SigNoz builds only when /api/v1/login is not there. SIGNOZ_ORG_ID
# is for SigNoz builds that ask for it at sign-in. Without the two variables
# it sends no credentials. Nothing is stored.
#
# Requirements: curl, python3.

set -euo pipefail

SIGNOZ_URL="${1:-http://localhost:3301}"
API_URL="${SIGNOZ_URL}/api/v1/dashboards"
DASHBOARD_DIR="$(cd "$(dirname "$0")" && pwd)"
RESPONSE="$(mktemp)"
trap 'rm -f "$RESPONSE"' EXIT

# Asks one sign-in endpoint and prints the token. Returns 0 with a token,
# 1 when SigNoz refused the sign-in, and 2 when the endpoint is not there:
# SigNoz answers a path it does not have with 404 or with its web page.
try_sign_in() {
  local path="$1" org_key="$2" token_key="$3" payload code
  payload=$(ORG_KEY="$org_key" python3 -c '
import json, os
body = {"email": os.environ["SIGNOZ_EMAIL"], "password": os.environ["SIGNOZ_PASSWORD"]}
if os.environ.get("SIGNOZ_ORG_ID"):
    body[os.environ["ORG_KEY"]] = os.environ["SIGNOZ_ORG_ID"]
print(json.dumps(body))')
  code=$(curl --silent --output "$RESPONSE" --write-out "%{http_code}" \
    --request POST "${SIGNOZ_URL}${path}" \
    --header "Content-Type: application/json" --data "$payload") || true
  CODE="$code" TOKEN_KEY="$token_key" python3 - "$RESPONSE" <<'PY'
import json, os, sys

body = open(sys.argv[1], encoding="utf-8", errors="replace").read()
if os.environ["CODE"] == "404" or body.lstrip().startswith("<"):
    sys.exit(2)
try:
    print(json.loads(body)["data"][os.environ["TOKEN_KEY"]])
except (ValueError, KeyError, TypeError):
    print(body[:300] or f"no answer (HTTP {os.environ['CODE']})", file=sys.stderr)
    sys.exit(1)
PY
}

sign_in() {
  local path status
  for path in /api/v1/login /api/v2/sessions/email_password; do
    status=0
    if [[ "$path" == /api/v1/login ]]; then
      try_sign_in "$path" orgId accessJwt || status=$?
    else
      try_sign_in "$path" orgID accessToken || status=$?
    fi
    case "$status" in
      0) return 0 ;;
      2) continue ;;
      *)
        echo "Sign-in to SigNoz at ${SIGNOZ_URL}${path} failed (see the answer above)." >&2
        echo "Check SIGNOZ_EMAIL and SIGNOZ_PASSWORD; if it asks for an org id, set SIGNOZ_ORG_ID." >&2
        return 1
        ;;
    esac
  done
  echo "SigNoz at ${SIGNOZ_URL} has no sign-in endpoint this script knows:" >&2
  echo "/api/v1/login and /api/v2/sessions/email_password answer 404 or the web page." >&2
  return 1
}

AUTH=()
if [[ -n "${SIGNOZ_EMAIL:-}" && -n "${SIGNOZ_PASSWORD:-}" ]]; then
  TOKEN="$(sign_in)"
  AUTH=(--header "Authorization: Bearer ${TOKEN}")
fi

echo "Importing Tumult dashboards to SigNoz at: ${SIGNOZ_URL}"
echo ""

success=0
failed=0

for f in "${DASHBOARD_DIR}"/*.json; do
  name="$(basename "$f")"
  printf "  Importing %-55s ... " "$name"

  http_code=$(curl \
    --silent \
    --output "$RESPONSE" \
    --write-out "%{http_code}" \
    --request POST \
    --header "Content-Type: application/json" \
    ${AUTH[@]+"${AUTH[@]}"} \
    --data "@${f}" \
    "${API_URL}") || true

  if [[ "$http_code" == "200" || "$http_code" == "201" ]]; then
    echo "OK (HTTP ${http_code})"
    success=$((success + 1))
  elif [[ "$http_code" == "401" || "$http_code" == "403" ]]; then
    # A new SigNoz has no account, so it refuses every dashboard: stop at
    # the first with what to do, not once per dashboard.
    echo "refused (HTTP ${http_code})"
    echo "SigNoz at ${SIGNOZ_URL} asks for a sign-in, so no dashboard was imported: make your account at ${SIGNOZ_URL}, then run SIGNOZ_EMAIL=<email> SIGNOZ_PASSWORD=<password> make dashboards (or put both in .env for make demo)." >&2
    exit 1
  else
    echo "FAILED (HTTP ${http_code})"
    head -c 300 "$RESPONSE" 2>/dev/null && echo
    failed=$((failed + 1))
  fi
done

echo ""
echo "Done: ${success} imported, ${failed} failed."

if [[ $failed -gt 0 ]]; then
  echo ""
  echo "Tip: if SigNoz is not ready yet, wait 30 s and run it again."
  echo "     On HTTP 401 or 403, set SIGNOZ_EMAIL and SIGNOZ_PASSWORD of your SigNoz account."
  exit 1
fi
