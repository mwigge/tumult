#!/usr/bin/env bash
# read-key.sh
#
# Makes the key that Tumult reads SigNoz with: a service account with the
# role signoz-viewer, which can change nothing, and a key of it. The key is
# the one line on stdout. Every other word goes to stderr.
#
# Usage:
#   ./read-key.sh [SIGNOZ_URL]            print a new key
#   ./read-key.sh --check [SIGNOZ_URL]    whether SigNoz takes the key on stdin
#
# SIGNOZ_URL defaults to http://localhost:3301. It signs in with SIGNOZ_EMAIL
# and SIGNOZ_PASSWORD, as import-dashboards.sh does. `make demo` runs it and
# gives the key to Krönika. A key is shown once and can not be read again, so
# a run without --check always makes a new one, for the same account.
#
# Requirements: curl, python3.

set -euo pipefail

CHECK=0
if [[ "${1:-}" == --check ]]; then
  CHECK=1
  shift
fi
SIGNOZ_URL="${1:-http://localhost:3301}"
# LOCAL TESTING ONLY: the account of the observe bundle, not a secret.
export SIGNOZ_EMAIL="${SIGNOZ_EMAIL:-admin@tumult.local}"
export SIGNOZ_PASSWORD="${SIGNOZ_PASSWORD:-Tumult-local-1}"
RESPONSE="$(mktemp)"
trap 'rm -f "$RESPONSE"' EXIT

# The name of the service account and the role it gets.
ACCOUNT=tumult-reader
ROLE=signoz-viewer

# shellcheck source=docker/signoz/signoz-api.sh
. "$(cd "$(dirname "$0")" && pwd)/signoz-api.sh"

if [[ "$CHECK" == 1 ]]; then
  IFS= read -r KEY || [[ -n "$KEY" ]]
  code="$(printf 'SIGNOZ-API-KEY: %s\n' "$KEY" \
    | ask GET /api/v1/service_accounts/me --header @-)"
  [[ "$code" == 200 ]] && value data name >/dev/null
  exit
fi

stop() {
  echo "Tumult got no key to read SigNoz at ${SIGNOZ_URL}: $1" >&2
  exit 1
}

# The id of the entry with the name $1 in the list at the path $2... of the
# answer. Fails when there is none.
id_of() {
  python3 - "$RESPONSE" "$@" 2>/dev/null <<'PY'
import json, sys

found = json.load(open(sys.argv[1], encoding="utf-8"))
for key in sys.argv[3:]:
    found = found[key]
print(next(one["id"] for one in found if one["name"] == sys.argv[2]))
PY
}

# The JSON object of the pairs NAME VALUE.
object() {
  python3 -c '
import json, sys
print(json.dumps(dict(zip(sys.argv[1::2], sys.argv[2::2]))))' "$@"
}

TOKEN="$(sign_in)" || stop "the sign-in did not work. Set SIGNOZ_EMAIL and SIGNOZ_PASSWORD to your account of this SigNoz."

code="$(ask_signed_in GET /api/v1/roles)"
role="$(id_of "$ROLE" data)" || stop "it has no role ${ROLE} (HTTP ${code}: $(answer))."

code="$(ask_signed_in GET "/api/v1/service_accounts?limit=100")"
if ! account="$(id_of "$ACCOUNT" data serviceAccounts)"; then
  code="$(ask_signed_in POST /api/v1/service_accounts --data-binary "$(object name "$ACCOUNT")")"
  account="$(value data id)" || stop "it made no service account (HTTP ${code}: $(answer))."
fi

# An account that has the role already is refused with 409.
code="$(ask_signed_in POST /api/v1/service_account_roles \
  --data-binary "$(object serviceAccountId "$account" roleId "$role")")"
[[ "$code" == 20[01] || "$code" == 409 ]] \
  || stop "the account got no role (HTTP ${code}: $(answer))."

# A key needs a name of its own. 0 is a key with no end: this SigNoz is for
# local testing.
name="kronika-$(date +%s)"
code="$(ask_signed_in POST "/api/v1/service_accounts/${account}/keys" \
  --data-binary "{\"name\":\"${name}\",\"expiresAt\":0}")"
value data key || stop "it made no key (HTTP ${code}: $(answer))."
