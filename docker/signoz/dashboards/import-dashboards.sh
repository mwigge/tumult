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
# sends the session token. SIGNOZ_ORG_ID is for SigNoz builds that ask for
# it at sign-in. Without them it sends no credentials. Nothing is stored.
#
# Requirements: curl, python3.

set -euo pipefail

SIGNOZ_URL="${1:-http://localhost:3301}"
API_URL="${SIGNOZ_URL}/api/v1/dashboards"
DASHBOARD_DIR="$(cd "$(dirname "$0")" && pwd)"
RESPONSE="$(mktemp)"
trap 'rm -f "$RESPONSE"' EXIT

sign_in() {
  local payload answer
  payload=$(python3 -c '
import json, os
body = {"email": os.environ["SIGNOZ_EMAIL"], "password": os.environ["SIGNOZ_PASSWORD"]}
if os.environ.get("SIGNOZ_ORG_ID"):
    body["orgID"] = os.environ["SIGNOZ_ORG_ID"]
print(json.dumps(body))')
  answer=$(curl --silent --request POST "${SIGNOZ_URL}/api/v2/sessions/email_password" \
    --header "Content-Type: application/json" --data "$payload") || answer=""
  if ! python3 -c 'import json, sys; print(json.load(sys.stdin)["data"]["accessToken"])' \
    <<<"$answer" 2>/dev/null; then
    echo "Sign-in to SigNoz at ${SIGNOZ_URL} failed: ${answer:-no answer}" >&2
    echo "If it says orgID is required, set SIGNOZ_ORG_ID." >&2
    return 1
  fi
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
