#!/bin/sh
# Krönika demo: three SLOs of the service api-worker, with the request
# history they are counted from, so the SLOs page has data on the first day.
#
#   api-worker-jobs-availability        active, met: about a quarter of its budget is left
#   api-worker-jobs-latency             active, met: its budget is nearly spent
#   api-worker-job-status-availability  a draft that misses its target, for an
#                                       approver (bob) to review
#
# An SLO is counted from the complete UTC days of its window, and a new demo
# has no past. So the script first sends the entry spans of api-worker for
# the last 14 days: made-up requests to /jobs and /jobs/{id}, with one bad
# day, 3 days ago. Then admin saves the SLOs and bob activates two of them
# (the person who saves a draft may not activate it).
#
# The spans say that they are made up: their resource has the attribute
# tumult.synthetic=true. Nothing sends such spans on to SigNoz.
#
# The OTLP/HTTP endpoint takes protobuf only, and this image has no Python,
# so the request is encoded here: the shell writes each byte as an octal
# escape into a text file, and one printf turns the file into the bytes.
#
# The script sends nothing for them when the first SLO exists already, so a
# second run of the seed adds no second copy of the spans.
#
# A fourth SLO, made-up-search-speed, is the limit that the page Performance
# shows for the made-up service made-up-search. tumultd of a demo writes the
# hours of that service by itself (tumult-api/src/odd/made_up.rs), and no span
# of it is ever sent, so the page SLOs has nothing to count for it.
#
# Usage: seed-slos.sh <api-base> <admin-auth-header> <approver-auth-header>
#        seed-slos.sh --print-day <days-ago>   write the request of one day to stdout
# Env:   KRONIKA_INGEST_TOKEN  bearer token of the OTLP endpoint (not for --print-day)
#        SLO_DIR               default: the folder of this script
#        SLO_DAYS              days of history, default 14
#        SLO_BAD_DAY           days ago of the bad day, default 3
#        SEED_NOW_S            now as Unix seconds, default the clock
set -eu

DIR=${SLO_DIR:-$(dirname "$0")}
DAYS=${SLO_DAYS:-14}
BAD_DAY=${SLO_BAD_DAY:-3}
NOW_S=${SEED_NOW_S:-$(date -u +%s)}
SERVICE=api-worker
ENVIRONMENT=demo
FIRST_SLO=api-worker-jobs-availability
MADE_UP_SLO=made-up-search-speed

fail() {
  echo "=== seed: slos FAILED: $*" >&2
  exit 1
}

# ── Protobuf, as octal escapes ────────────────────────────────────────────
# Each helper prints escapes such as \012\003 and nothing else, so the
# number of bytes of a piece is the length of its text divided by 4.

# A text as escapes.
esc() {
  printf '%s' "$1" | od -An -v -to1 | tr -d '\n' | sed 's/ *\([0-7][0-7][0-7]\)/\\\1/g'
}

# A varint.
varint() {
  v=$1
  while [ "$v" -ge 128 ]; do
    printf '\\%03o' $(((v & 127) | 128))
    v=$((v >> 7))
  done
  printf '\\%03o' "$v"
}

# A 64-bit number, lowest byte first.
fixed64() {
  printf '\\%03o\\%03o\\%03o\\%03o\\%03o\\%03o\\%03o\\%03o' \
    $(($1 & 255)) $((($1 >> 8) & 255)) $((($1 >> 16) & 255)) $((($1 >> 24) & 255)) \
    $((($1 >> 32) & 255)) $((($1 >> 40) & 255)) $((($1 >> 48) & 255)) $((($1 >> 56) & 255))
}

# A length-delimited field: its number, then its payload as escapes.
field() {
  varint $((($1 << 3) | 2))
  varint $((${#2} / 4))
  printf '%s' "$2"
}

# KeyValue with a string value, and with an integer value below 16384.
kv_string() {
  field 1 "$(esc "$1")"
  field 2 "$(field 1 "$(esc "$2")")"
}
kv_int() {
  field 1 "$(esc "$1")"
  field 2 "\\030$(varint "$2")"
}
# KeyValue with the value true.
kv_true() {
  field 1 "$(esc "$1")"
  field 2 "\\020\\001"
}

# ── One day of requests ───────────────────────────────────────────────────

# The spans of one operation on one day, as escapes on stdout.
#   $1 the day as days ago, $2 the number of the operation, $3 its route,
#   $4 how many requests, $5 every n-th request fails with HTTP 500,
#   $6 of every 50 requests, how many are slow
spans_of() {
  ago=$1
  op=$2
  count=$4
  fail_every=$5
  slow_of_50=$6
  day_start_s=$(((NOW_S / 86400 - ago) * 86400))
  step_ms=$((86400000 / count))
  # What every span of the operation shares: name, kind, route and method.
  shared="$(field 5 "$(esc "GET $3")")\\060\\002"
  shared="$shared$(field 9 "$(kv_string http.route "$3")")"
  shared="$shared$(field 9 "$(kv_string http.request.method GET)")"
  ok="$(field 9 "$(kv_int http.response.status_code 200)")"
  broken="$(field 9 "$(kv_int http.response.status_code 500)")\\172\\002\\030\\002"
  # trace_id (2 + 16 bytes), span_id (2 + 8) and the two times (2 * 9).
  fixed_len=$((18 + 10 + 18 + ${#shared} / 4))
  ok_len=$((fixed_len + ${#ok} / 4))
  broken_len=$((fixed_len + ${#broken} / 4))
  i=0
  while [ "$i" -lt "$count" ]; do
    if [ $((i % fail_every)) -eq 7 ]; then
      tail=$broken
      len=$broken_len
    else
      tail=$ok
      len=$ok_len
    fi
    if [ $((i % 50)) -lt "$slow_of_50" ]; then
      took_ms=$((600 + i % 400))
    else
      took_ms=$((40 + (i * 37) % 200))
    fi
    start_ns=$(((day_start_s * 1000 + i * step_ms) * 1000000))
    # ScopeSpans.spans, then the ids: the day, the operation and the request.
    printf '\\022'
    varint "$len"
    printf '\\012\\020\\164\\165\\155\\165\\154\\164\\055\\163\\154\\157\\055\\%03o\\%03o\\%03o\\%03o\\001' \
      $((ago & 255)) "$op" $((i >> 8)) $((i & 255))
    printf '\\022\\010\\163\\154\\157\\%03o\\%03o\\%03o\\%03o\\001' \
      $((ago & 255)) "$op" $((i >> 8)) $((i & 255))
    printf '\\071'
    fixed64 "$start_ns"
    printf '\\101'
    fixed64 $((start_ns + took_ms * 1000000))
    printf '%s%s' "$shared" "$tail"
    i=$((i + 1))
  done
}

# The ExportTraceServiceRequest of one day, as bytes on stdout.
request_of() {
  if [ "$1" -eq "$BAD_DAY" ]; then
    # The bad day: 1 request in 100 fails and 2 in 5 are slow.
    spans_of "$1" 1 /jobs 600 100 20 >"$WORK/spans"
    spans_of "$1" 2 '/jobs/{id}' 300 50 20 >>"$WORK/spans"
  else
    spans_of "$1" 1 /jobs 600 500 1 >"$WORK/spans"
    spans_of "$1" 2 '/jobs/{id}' 300 300 1 >>"$WORK/spans"
  fi
  spans_len=$(($(wc -c <"$WORK/spans") / 4))
  # ResourceSpans: the resource, then one ScopeSpans with every span.
  scope_head="\\022$(varint "$spans_len")"
  body_len=$((${#RESOURCE} / 4 + ${#scope_head} / 4 + spans_len))
  printf '\\012%s%s%s' "$(varint "$body_len")" "$RESOURCE" "$scope_head" >"$WORK/head"
  # One printf turns the escapes into the bytes.
  # shellcheck disable=SC2059
  printf "$(cat "$WORK/head" "$WORK/spans")"
}

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

RESOURCE=$(field 1 "$(
  field 1 "$(kv_string service.name "$SERVICE")"
  field 1 "$(kv_string service.version 1.4.2)"
  field 1 "$(kv_string deployment.environment.name "$ENVIRONMENT")"
  field 1 "$(kv_true tumult.synthetic)"
)")

if [ "${1:-}" = "--print-day" ]; then
  request_of "$2"
  exit 0
fi

API=$1
AUTH=$2
APPROVER_AUTH=$3
CT='content-type: application/json'
[ -n "${KRONIKA_INGEST_TOKEN:-}" ] || fail "KRONIKA_INGEST_TOKEN is not set"

# One API call; prints the body on 2xx, fails with status and body otherwise.
# $1 method, $2 path, $3 auth header, $4 optional body file.
call() {
  if [ -n "${4:-}" ]; then
    code=$(curl -s -o "$WORK/out" -w '%{http_code}' -X "$1" -H "$3" -H "$CT" \
      --data-binary "@$4" "$API$2") || fail "$1 $2: daemon unreachable"
  else
    code=$(curl -s -o "$WORK/out" -w '%{http_code}' -X "$1" -H "$3" "$API$2") \
      || fail "$1 $2: daemon unreachable"
  fi
  case $code in
    2*) cat "$WORK/out" ;;
    *) fail "$1 $2 -> HTTP $code: $(cat "$WORK/out")" ;;
  esac
}

# Whether the daemon has the SLO $1.
has_slo() {
  code=$(curl -s -o /dev/null -w '%{http_code}' -H "$AUTH" "$API/slos/$1") \
    || fail "GET /slos/$1: daemon unreachable"
  [ "$code" = 200 ]
}

if ! has_slo "$MADE_UP_SLO"; then
  call POST /slos "$AUTH" "$DIR/made-up/search-speed.json" >/dev/null
  call POST "/slos/$MADE_UP_SLO/activate" "$APPROVER_AUTH" >/dev/null
  echo "=== seed: the limit of made-up-search on the page Performance"
fi

if has_slo "$FIRST_SLO"; then
  echo "=== seed: the demo SLOs exist already, nothing to do"
  exit 0
fi

echo "=== seed: sending $DAYS days of requests of $SERVICE"
ago=$DAYS
while [ "$ago" -ge 1 ]; do
  request_of "$ago" >"$WORK/request.bin"
  code=$(curl -s -o "$WORK/out" -w '%{http_code}' -X POST \
    -H "Authorization: Bearer $KRONIKA_INGEST_TOKEN" \
    -H 'content-type: application/x-protobuf' --data-binary "@$WORK/request.bin" \
    "${API%/api}/v1/traces") || fail "POST /v1/traces: daemon unreachable"
  case $code in
    2*) ;;
    *) fail "POST /v1/traces of day -$ago -> HTTP $code: $(cat "$WORK/out")" ;;
  esac
  ago=$((ago - 1))
done

# The daemon stores spans in batches. A saved SLO counts its window at once,
# so wait until the lake proposes SLIs for the service: then the spans are in.
tries=0
while :; do
  # Not in a pipe: a failed call must end the script, not a subshell.
  call GET "/slo/suggest?service=$SERVICE&range=30d" "$AUTH" >"$WORK/suggest"
  if grep -q '"/jobs"' "$WORK/suggest"; then break; fi
  tries=$((tries + 1))
  [ "$tries" -lt 30 ] || fail "the spans of $SERVICE did not reach the lake within 30 s"
  sleep 1
done

for slo in jobs-availability jobs-latency job-status-availability; do
  call POST /slos "$AUTH" "$DIR/$slo.json" >/dev/null
done
for id in api-worker-jobs-availability api-worker-jobs-latency; do
  call POST "/slos/$id/activate" "$APPROVER_AUTH" >/dev/null
done
echo "=== seed: 3 SLOs of $SERVICE: 2 active, 1 draft for an approver to review"
