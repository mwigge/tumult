#!/usr/bin/env bash
# DORA Art. 8 live proof: a fresh daemon with a register of two legal
# entities, one under the full framework and one under the simplified one.
# Verified manual records are entered through the API the way people
# enter them (alice enters and submits, bob verifies), and every value is
# read back from GET /api/dora and GET /api/dora/{article}. No mocks. Exit
# non-zero on any failed expectation. Run it three times in a row.
#
#   (cd web && npm ci && npm run build)
#   cargo build -p tumultd
#   bash scripts/proof/dora-art8/proof.sh [run-number]
#
# The daemon listens on two ports that are free when the proof starts, and
# every write is preceded by a check that the listener on the HTTP port is
# the daemon this script started: the proof never posts into another
# daemon. Work files land under $PROOF_WORK/run-<n> (default: a new temp
# dir). The lake has no user, so the API takes the names of the people
# from the request.
set -euo pipefail
S="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$S/../../.." && pwd)"
BIN=${TUMULT_BIN_DIR:-$REPO/target/debug}

pass() { echo "  ok   $1"; }
fail() { echo "  FAIL $1"; exit 1; }

RUN=${1:-1}
[[ "$RUN" =~ ^[0-9]{1,6}$ ]] || { echo "  FAIL run number must be digits, got '$RUN'"; exit 1; }
if [[ -n "${PROOF_WORK:-}" ]]; then
    mkdir -p -- "$PROOF_WORK"
    ROOT=$(cd -- "$PROOF_WORK" && pwd -P)
else
    ROOT=$(mktemp -d -t dora-art8-proof.XXXXXX)
    ROOT=$(cd -- "$ROOT" && pwd -P)
fi
# The work dir is removed and made again: it must be a run-<n> directory
# directly under a root that is neither /, the home directory nor the
# repository.
case "$ROOT" in
    /|"$HOME"|"$REPO"|"$REPO"/*) echo "  FAIL refusing to work under '$ROOT'"; exit 1 ;;
    /*) ;;
    *) echo "  FAIL the work root must be an absolute path, got '$ROOT'"; exit 1 ;;
esac
WORK=$ROOT/run-$RUN
[[ "$WORK" == "$ROOT/run-$RUN" && "$(dirname -- "$WORK")" == "$ROOT" ]] || fail "unexpected work dir '$WORK'"
[[ ! -L "$WORK" ]] || fail "'$WORK' is a symbolic link"
rm -rf -- "$WORK"
mkdir -p -- "$WORK"

[[ -x "$BIN/tumultd" ]] || fail "no tumultd in $BIN (cargo build -p tumultd)"
command -v ss >/dev/null || fail "ss (iproute2) is needed to check who listens on the proof port"

# Two ports that are free now. The daemon binding them is checked below.
read -r GRPC_PORT HTTP_PORT < <(python3 -c '
import socket
socks = [socket.socket() for _ in range(2)]
for s in socks: s.bind(("127.0.0.1", 0))
print(*[s.getsockname()[1] for s in socks])')
[[ "$GRPC_PORT" =~ ^[0-9]+$ && "$HTTP_PORT" =~ ^[0-9]+$ ]] || fail "could not find two free ports"

export TUMULT_LAKE_PATH=$WORK/lake.duckdb
export KRONIKA_OTLP_GRPC_ADDR=127.0.0.1:$GRPC_PORT
export KRONIKA_OTLP_HTTP_ADDR=127.0.0.1:$HTTP_PORT
export KRONIKA_METRICS_DIR=$REPO/metrics
export KRONIKA_ORG_FILE=$WORK/org.yaml
URL=http://127.0.0.1:$HTTP_PORT
ENV=proof
BANK=506700GE1G29325QX363
FIRM=529900T8BM49AURSDO55
DAY_NS=86400000000000

py() { python3 -c "import json,sys; d=json.load(sys.stdin); $1"; }

DPID=
# The daemon this script started is alive and is the listener on the HTTP
# port. Anything else aborts the proof before a byte is written.
own_daemon() {
    [[ -n "$DPID" ]] || fail "no daemon started"
    kill -0 "$DPID" 2>/dev/null || { tail -20 "$WORK/tumultd.log"; fail "the proof daemon (pid $DPID) is not running"; }
    local listeners
    listeners=$(ss -H -ltnp "sport = :$HTTP_PORT")
    [[ -n "$listeners" ]] || fail "nothing listens on port $HTTP_PORT"
    if grep -v "pid=$DPID," <<<"$listeners" | grep -q .; then
        fail "port $HTTP_PORT is held by another process: $listeners"
    fi
}
post() { # <path>; the JSON body on stdin
    own_daemon
    curl -fsS --data-binary @- -H 'content-type: application/json' "$URL$1"
}

start_daemon() {
    if [[ -n "$(ss -H -ltn "sport = :$HTTP_PORT")" || -n "$(ss -H -ltn "sport = :$GRPC_PORT")" ]]; then
        fail "port $HTTP_PORT or $GRPC_PORT was taken before the daemon started"
    fi
    RUST_LOG=warn "$BIN/tumultd" serve >>"$WORK/tumultd.log" 2>&1 &
    DPID=$!
    for _ in $(seq 1 60); do
        kill -0 "$DPID" 2>/dev/null || { cat "$WORK/tumultd.log"; fail "the daemon exited at start"; }
        curl -fs "$URL/healthz" >/dev/null 2>&1 && break
        sleep 0.5
    done
    curl -fs "$URL/healthz" >/dev/null || { cat "$WORK/tumultd.log"; fail "daemon did not come up"; }
    own_daemon
}
stop_daemon() {
    [[ -n "$DPID" ]] || return 0
    kill "$DPID" 2>/dev/null || true
    wait "$DPID" 2>/dev/null || true
    DPID=
}
trap stop_daemon EXIT

# Poll a document until the expression holds for it.
until_true() { # <path> <file> <python expression over d>
    for _ in $(seq 1 60); do
        curl -fs "$URL$1" >"$2"
        py "import sys; sys.exit(0 if ($3) else 1)" <"$2" && return 0
        sleep 0.5
    done
    fail "$1 never satisfied: $3"
}

# A verified record of <exercise type> against <system>, <days> days ago,
# citing <row>: entered and submitted by alice, verified by bob.
record() { # <system> <exercise type> <days ago> <row>
    local at id
    at=$(python3 -c "import time; print(time.time_ns() - $3 * $DAY_NS)")
    id=$(python3 -c '
import json, sys
system, kind, at, row = sys.argv[1:]
print(json.dumps({
    "experiment_name": f"{row} for {system}",
    "exercise_type": kind,
    "executed_at_ns": int(at),
    "hypothesis": "The register and the plans match what runs",
    "method": "The owners went through the register line by line",
    "outcome_status": "passed",
    "target_system": system,
    "target_environment": "'"$ENV"'",
    "entered_by": "alice",
    "attestation": "I attest that this record reflects the review.",
    "framework_refs": [row],
}))' "$1" "$2" "$at" "$4" | post /api/manual/experiments | py 'print(d["id"])')
    echo '{"by": "alice"}' | post "/api/manual/experiments/$id/submit" >/dev/null
    echo '{"reviewer": "bob", "note": "checked"}' | post "/api/manual/experiments/$id/verify" \
        | py 'assert d["status"]=="verified", d'
}

# The cells of one row of an article document: {function: (state, v)}.
CELLS='cells=lambda doc, row: {e["entity_id"]:(e["state"], e["v"]) for r in doc["requirements"] if r["id"]==row for e in r["entities"]}'

ART8='["dora.art8.1","dora.art8.2","dora.art8.3","dora.art8.4","dora.art8.5","dora.art8.6","dora.art8.7"]'

echo "[1] start tumultd on a fresh lake with a bank (full) and a firm (simplified)"
cp "$S/org.yaml" "$WORK/org.yaml"
start_daemon
until_true "/api/dora?lei=$BANK" "$WORK/bank0.json" 'd["register_state"]=="ok" and len(d["functions"])==2'
py 'assert d["profile"]=="full" and d["lei"]=="'"$BANK"'", (d["profile"], d["lei"])
assert d["registry_version"]=="2026.12", d["registry_version"]
assert "8" in [a["article"] for a in d["articles"]], [a["article"] for a in d["articles"]]
assert not [r for r in d["na"]["rows"] if r["article"]=="8"], d["na"]["rows"]' <"$WORK/bank0.json"
pass "the bank is scored under the full profile with registry 2026.12, and Art. 8 is one of its articles"

echo "[2] the Art. 8 rows of the bank before any record"
curl -fs "$URL/api/dora/8?lei=$BANK" >"$WORK/art8-0.json"
py "$CELLS"'
assert d["title"]=="Identification", d["title"]
ids=[r["id"] for r in d["requirements"]]
assert ids=='"$ART8"', ids
assert cells(d,"dora.art8.1")=={"cif-0001":("known",0.0),"cif-0002":("known",0.0)}, cells(d,"dora.art8.1")
r={r["id"]:r for r in d["requirements"]}
for row in ["dora.art8.2","dora.art8.3","dora.art8.5","dora.art8.6","dora.art8.7"]:
    assert r[row]["state"]=="unknown" and r[row]["reason"]==f"no record citing {row} on file", r[row]
assert r["dora.art8.4"]["state"]=="unknown" and r["dora.art8.4"]["reason"]=="no dependency topology observed", r["dora.art8.4"]
assert cells(d,"dora.art8.5")=={"cif-0001":("unknown",None)}, cells(d,"dora.art8.5")
for row in r.values():
    print("     ", row["cite"], row["state"], row["status"], "|", row["title"])' <"$WORK/art8-0.json"
pass "seven rows: 8(1) scores 0 with no review on record, the attestation rows are unknown, 8(4) waits for an observed topology"

echo "[2b] the Art. 8(5) row binds the critical function, and its note says the Star Map peers are no evidence"
py 'r=[r for r in d["requirements"] if r["id"]=="dora.art8.5"][0]
assert r["cite"]=="Art. 8(5)" and r["title"].startswith("Processes dependent on ICT third-party service providers"), r
assert r["scope"]=="critical,important" and r["scope_basis"]=="house", r
assert [e["entity_id"] for e in r["entities"]]==["cif-0001"], r["entities"]
h=r["help"]
for words in ["external peers on the Star Map","not an ICT third-party service provider","not counted as evidence"]:
    assert words in h, (words, h)
assert [x["help"] for x in d["requirements"] if x["id"]!="dora.art8.5"]==[None]*6
print("      help:", h)' <"$WORK/art8-0.json"
curl -fs "$URL/api/dora?lei=$BANK" >"$WORK/bank-help.json"
python3 -c '
import json, sys
art, doc = (json.load(open(path)) for path in sys.argv[1:])
h=[r for r in art["requirements"] if r["id"]=="dora.art8.5"][0]["help"]
e=[e for e in doc["expectations"] if e["id"]=="dora.art8.5"][0]
assert e["help"]==h and e["scope_basis"]=="house", e' "$WORK/art8-0.json" "$WORK/bank-help.json"
pass "8(5) asks only Payments; GET /api/dora/8 and the expectation table carry the same note"

echo "[3] reviews of Payments 100 days ago and of Reporting 400 days ago, an exit plan drill of Payments, a record of the Payments providers"
record payments-api other 100 dora.art8.1
record reporting-api other 400 dora.art8.1
record payments-api drill 30 dora.art28.8
record payments-api other 30 dora.art8.5
pass "four records entered by alice and verified by bob through the API"

echo "[4] Art. 8(1) holds for the review inside the year, not for the one older than a year"
until_true "/api/dora/8?lei=$BANK" "$WORK/art8-1.json" \
    '[e for r in d["requirements"] if r["id"]=="dora.art8.1" for e in r["entities"] if e["v"] and e["v"]>0]'
py "$CELLS"'
c=cells(d,"dora.art8.1")
assert c["cif-0001"]==("known",1.0), c
assert c["cif-0002"][0]=="known" and 0<c["cif-0002"][1]<1, c
print("      dora.art8.1:", c)' <"$WORK/art8-1.json"
pass "Payments, reviewed 100 days ago, scores 1.0; Reporting, reviewed 400 days ago, scores less"

echo "[4b] Art. 8(5) holds for Payments on the verified record"
until_true "/api/dora/8?lei=$BANK" "$WORK/art8-5.json" \
    '[e for r in d["requirements"] if r["id"]=="dora.art8.5" for e in r["entities"] if e["v"]==1.0]'
py "$CELLS"'
c=cells(d,"dora.art8.5")
assert c=={"cif-0001":("known",1.0)}, c
print("      dora.art8.5:", c)' <"$WORK/art8-5.json"
pass "the record covers Payments in full; Reporting, of the tier other, is not asked"

echo "[5] Art. 28(8) binds only the critical function"
until_true "/api/dora/28?lei=$BANK" "$WORK/art28.json" \
    '[e for r in d["requirements"] if r["id"]=="dora.art28.8" for e in r["entities"] if e["v"]==1.0]'
py "$CELLS"'
c=cells(d,"dora.art28.8")
assert c=={"cif-0001":("known",1.0)}, c
r=[r for r in d["requirements"] if r["id"]=="dora.art28.8"][0]
assert r["scope"]=="critical,important" and r["scope_basis"]=="regulation", r
print("      dora.art28.8:", c)' <"$WORK/art28.json"
pass "the exit plan row has one cell, Payments, and the drill covers it in full"

echo "[6] the simplified firm gets not applicable for every Art. 8 row"
until_true "/api/dora?lei=$FIRM" "$WORK/firm.json" 'd["register_state"]=="ok" and len(d["functions"])==1'
py 'assert d["profile"]=="simplified" and d["lei"]=="'"$FIRM"'", (d["profile"], d["lei"])
assert "8" not in [a["article"] for a in d["articles"]], [a["article"] for a in d["articles"]]
na=[r["id"] for r in d["na"]["rows"] if r["article"]=="8"]
assert na=='"$ART8"', na
assert not [c for c in d["cells"] if c["article"]=="8"], "no Art. 8 cell"' <"$WORK/firm.json"
curl -fs "$URL/api/dora/8?lei=$FIRM" >"$WORK/firm-art8.json"
py 'assert d["requirements"]==[] and d["na_rows"]==7, (d["requirements"], d["na_rows"])' <"$WORK/firm-art8.json"
pass "no Art. 8 row is scored for the firm: all seven are listed as not applicable"

stop_daemon
echo "ALL DORA ART. 8 PROOF CHECKS PASSED (run $RUN)"
