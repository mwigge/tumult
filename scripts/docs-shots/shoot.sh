#!/usr/bin/env bash
# Take the pictures of the docs and put them in the docs. See README.md next
# to this file. The list of every picture is shots.json.
#
# Usage: scripts/docs-shots/shoot.sh check            the list, with no stack
#        scripts/docs-shots/shoot.sh docs [name ...]  Krönika with data of its own
#        scripts/docs-shots/shoot.sh mock             the pages with a mocked API
#        scripts/docs-shots/shoot.sh demo [--reset] [group ...]
#                                                    the stack of make demo
#        scripts/docs-shots/shoot.sh put              the pictures into the docs
#        scripts/docs-shots/shoot.sh all              all of them, in this order
#        scripts/docs-shots/shoot.sh cast [file]      the terminal recording
#
# The pictures go to DOCS_SHOTS_OUT; nothing changes in docs/ before put.
# A picture that fails its check is there as <name>.failed.png, and put
# leaves its place in the docs alone.
#
# `docs` starts tumultd on loopback ports with a lake, a tool policy and
# tokens of its own, seeds it as make demo does, adds the data of data.py
# and stops it. It starts no container.
#
# `demo` asks the running stack of make demo for runs and approves them, so
# start from a stack that no one used: `demo --reset` makes one, and DELETES
# ALL THE DATA of the stack.
#
# Env:
#   DOCS_SHOTS_OUT          where the pictures go (default docs-shots-out)
#   DOCS_SHOTS_ALL=1        take the pictures that are still right too
#   DOCS_SHOTS_WAITING      skip or only: the pictures that depend on a change
#                           still under way (`depends` in shots.json)
#   DOCS_SHOTS_BIN          a folder with tumultd and tumult (default: both
#                           from the image DOCS_SHOTS_IMAGE)
#   DOCS_SHOTS_IMAGE        default tumult-kronika:latest, as make demo builds
#   DOCS_SHOTS_GRPC_PORT    loopback OTLP gRPC port (default 34317)
#   DOCS_SHOTS_HTTP_PORT    loopback API and web UI port (default 34318)
#   DOCS_SHOTS_TARGET_PORT  loopback port of the checkout service (default 34380)
#   DOCS_SHOTS_CACHE        where the work dir goes (default ~/.cache)
#   DOCS_SHOTS_KEEP=1       keep the daemon of `docs` up until Ctrl-C, to take
#                           single pictures again with shoot.mjs
#   LAB_BROWSER_PYTHON      a Python with playwright, for `demo`
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
OUT=$(realpath -m "${DOCS_SHOTS_OUT:-$ROOT/docs-shots-out}")
GRPC_PORT=${DOCS_SHOTS_GRPC_PORT:-34317}
HTTP_PORT=${DOCS_SHOTS_HTTP_PORT:-34318}
TARGET_PORT=${DOCS_SHOTS_TARGET_PORT:-34380}
IMAGE=${DOCS_SHOTS_IMAGE:-tumult-kronika:latest}

step() { printf '== docs-shots: %s\n' "$*"; }
fail() {
  printf 'docs-shots: %s\n' "$*" >&2
  exit 1
}
need() {
  local tool
  for tool in "$@"; do
    command -v "$tool" >/dev/null || fail "$tool is not installed"
  done
}
need_browser() {
  [ -f "$ROOT/web/node_modules/playwright/index.mjs" ] ||
    fail "no Playwright: run npm ci and npx playwright install chromium in web"
}
shots() { python3 -B "$HERE/shots.py" "$@"; }

# A work dir of its own for the tokens, the binaries and the lake of one
# command. It goes with the command. tumultd takes no tool policy from below a
# folder that others may write, such as /tmp, so it is in the cache of the user.
work_dir() {
  local cache=${DOCS_SHOTS_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}}
  mkdir -p "$cache"
  WORK=$(mktemp -d "$cache/docs-shots.XXXXXX")
  chmod 700 "$WORK"
  trap 'rm -rf "$WORK"' EXIT
}

# tumultd and tumult of the run, in $WORK/bin.
binaries() {
  mkdir -p "$WORK/bin"
  if [ -n "${DOCS_SHOTS_BIN:-}" ]; then
    cp "$DOCS_SHOTS_BIN/tumultd" "$DOCS_SHOTS_BIN/tumult" "$WORK/bin/"
    return
  fi
  need docker
  local container
  container=$(docker create "$IMAGE") || fail "no image $IMAGE: run make demo, or set DOCS_SHOTS_BIN"
  docker cp -q "$container:/usr/local/bin/tumultd" "$WORK/bin/tumultd"
  docker cp -q "$container:/usr/local/bin/tumult" "$WORK/bin/tumult"
  docker rm "$container" >/dev/null
}

docs_stack() {
  local then=$1
  shift
  need node python3 curl jq oha
  need_browser
  local port
  for port in "$GRPC_PORT" "$HTTP_PORT" "$TARGET_PORT"; do
    if curl -s -o /dev/null "http://127.0.0.1:$port/"; then
      fail "port $port answers already; set DOCS_SHOTS_*_PORT"
    fi
  done
  work_dir
  binaries
  mkdir -p "$OUT"
  DOCS_SHOTS_WORK=$WORK DOCS_SHOTS_GRPC_PORT=$GRPC_PORT DOCS_SHOTS_HTTP_PORT=$HTTP_PORT \
    DOCS_SHOTS_TARGET_PORT=$TARGET_PORT DOCS_SHOTS_OUT=$OUT \
    python3 -B "$HERE/stack.py" "$then" "$@"
}

mocked() {
  need node
  need_browser
  local specs
  mapfile -t specs < <(shots specs)
  if [ "${#specs[@]}" -eq 0 ]; then
    step "no mocked picture to take"
    return
  fi
  local raw="$OUT/mock"
  mkdir -p "$raw"
  # A spec takes every picture of its file; only the ones of the list count.
  (cd "$ROOT/web" && SHOTS_OUT="$raw/" npx playwright test \
    --config playwright.docs-shots.config.ts "${specs[@]}")
  shots pick "$raw" "$OUT"
}

command=${1:-}
[ "$#" -gt 0 ] && shift
case "$command" in
  check) shots check ;;
  docs)
    step "Krönika with data of its own, on 127.0.0.1:$HTTP_PORT"
    docs_stack pictures "$@"
    ;;
  cast)
    docs_stack cast "$(realpath -m "${1:-$ROOT/docs/demo/tumult-demo.cast}")"
    ;;
  mock)
    step "the pages with a mocked API"
    mocked
    ;;
  demo)
    need docker node python3 curl jq
    need_browser
    work_dir
    mkdir -p "$OUT"
    DOCS_SHOTS_OUT=$OUT DOCS_SHOTS_WORK=$WORK python3 -B "$HERE/demo.py" "$@"
    ;;
  put) shots put "$OUT" ;;
  all)
    # Each part runs even when one before it failed, so one pass gives as
    # many pictures as it can. The pass then ends with an error.
    status=0
    shots check || exit 1
    "$0" docs || status=1
    "$0" mock || status=1
    "$0" demo --reset "$@" || status=1
    "$0" put || status=1
    exit "$status"
    ;;
  *)
    sed -n '2,/^set -euo/p' "$0" | sed 's/^# \{0,1\}//; $d'
    exit 2
    ;;
esac
