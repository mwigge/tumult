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

# shellcheck source=docker/signoz/signoz-api.sh
. "${DASHBOARD_DIR}/../signoz-api.sh"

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
  code="$(ask_signed_in POST /api/v2/dashboards --data-binary "@${f}")"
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
