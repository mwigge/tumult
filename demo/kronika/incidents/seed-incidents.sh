#!/bin/sh
# Krönika demo: import the demo incident through the API, as
# `tumult incident import` does. The file is made up: one major incident of
# the demo entity, linked to the function cif-0001, the service api-worker
# and the api-worker freeze test that the seed runs. Its intermediate report
# was sent late, so the Incidents page shows a lateness text. The seed runs
# the test after the incident, so the incident shows as closed.
#
# The file names each day as @D-n@: the day n days before the seed day. So
# the incident stays inside the 365 days the DORA rows count, whenever the
# demo starts.
#
# Usage: seed-incidents.sh <api-base> <auth-header>
#        seed-incidents.sh --print    print the file with its days filled in
# Env:   INCIDENT_FILE  default demo-incident.json next to this script
#        SEED_TODAY     the seed day as YYYY-MM-DD, default today in UTC
set -eu

FILE=${INCIDENT_FILE:-$(dirname "$0")/demo-incident.json}
TODAY=${SEED_TODAY:-$(date -u +%F)}

fail() {
  echo "=== seed: incidents FAILED: $*" >&2
  exit 1
}

# The file with each @D-n@ replaced by its day.
filled() {
  set --
  for token in $(grep -o '@D-[0-9]*@' "$FILE" | sort -u); do
    n=${token#@D-}
    n=${n%@}
    day=$(date -u -d "$TODAY - $n days" +%F) || fail "cannot count $n days back from $TODAY"
    set -- "$@" -e "s/$token/$day/g"
  done
  [ $# -gt 0 ] || fail "$FILE names no day"
  sed "$@" "$FILE"
}

if [ "${1:-}" = "--print" ]; then
  filled
  exit 0
fi

API=$1
AUTH=$2
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

filled >"$WORK/incident.json"
code=$(curl -s -o "$WORK/out" -w '%{http_code}' -X POST -H "$AUTH" \
  -H 'content-type: application/octet-stream' --data-binary "@$WORK/incident.json" \
  "$API/incidents/import?format=tumult") || fail "POST /incidents/import: daemon unreachable"
case $code in
  2*) echo "=== seed: demo incident imported: $(cat "$WORK/out")" ;;
  *) fail "POST /incidents/import -> HTTP $code: $(cat "$WORK/out")" ;;
esac
