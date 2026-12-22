#!/usr/bin/env bash
# Live proof of the images of make demo (round 3.1.1, B1). Two parts.
#
#   bash scripts/proof/images/proof.sh https [run-number]
#     Builds again the stage of each image that runs apt (docker build
#     --no-cache-filter STAGE --progress=plain): tumult, tumultd, demo-app,
#     demo-traffic and the labs image, and forecastd with PROOF_FORECASTD=1
#     (it downloads PyTorch again). The other stages come from the build
#     cache after the first run. check.py https: each build fetched its
#     packages, and every fetch of Debian, and of the PostgreSQL repository
#     for tumult, went over HTTPS.
#
#   bash scripts/proof/images/proof.sh pull [run-number]
#     make demo of a clean clone at the tag of a release pulls the images
#     of that release. The proof clones this checkout and checks out
#     PROOF_TAG (by default the newest release of CHANGELOG.md, so the
#     default follows each release). A release before 3.1.1 has the old start
#     script: the proof puts scripts/demo-up.sh of this checkout in the
#     clone, commits it and moves the tag onto that commit, in the clone
#     only. So the clone is clean at the tag of its version. Then
#     sh scripts/demo-up.sh --start-only. check.py pull: the script said it
#     pulls and builds only the rest; tumult, tumult-kronika:latest and
#     tumult-mcp:demo are the images of the release, for the architecture
#     of this Docker; tumultd and tumult-mcp run them; Krönika answers.
#     v3.1.0 has amd64 images only: on Apple silicon, name a later one.
#
# Needs docker with compose v2 and buildx, git and python3. The pull part
# starts the compose project tumult-demo, so its ports must be free. A
# project tumult-demo that is there already, with containers or volumes,
# is left alone unless PROOF_REPLACE=1: then it is removed with its data
# first. The pull part removes the project with its data at the end.
# Evidence lands in PROOF_WORK (default: a new temp dir). Exit 0 on PASS, 1
# when a check fails, 2 when a tool is missing or the host is not ready.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
part="${1:-}"
run="${2:-1}"
case "$part" in
    https|pull) ;;
    *) echo "usage: $0 https|pull [run-number]" >&2; exit 2 ;;
esac
[[ "$run" =~ ^[0-9]{1,6}$ ]] || { echo "run number must be an integer, got '$run'" >&2; exit 2; }

for tool in docker git python3; do
    command -v "$tool" >/dev/null 2>&1 || { echo "this proof needs $tool"; exit 2; }
done

# Nothing of the caller's environment may change the stack.
unset KRONIKA_BOOTSTRAP_ADMIN_PASSWORD KRONIKA_BOOTSTRAP_TOKEN KRONIKA_INGEST_TOKEN \
    KRONIKA_HOST_GRPC_PORT KRONIKA_HOST_HTTP_PORT KRONIKA_NAME_PREFIX KRONIKA_IMAGE \
    KRONIKA_ENTITY_EVENTS TUMULT_MCP_DAEMON_TOKEN TUMULT_MCP_TOKEN TUMULTD_FORECAST_URL \
    TUMULT_BUILD SIGNOZ COMPOSE_PROFILES COMPOSE_PROJECT_NAME COMPOSE_FILE COMPOSE_ENV_FILES \
    MAKEFLAGS

work="${PROOF_WORK:-$(mktemp -d)}"
mkdir -p "$work"
checklog="$work/check-$part-run$run.log"
: >"$checklog"
echo "run $run of the part $part; evidence in $work"

# ── https ──────────────────────────────────────────────────────

# One build: NAME DOCKERFILE CONTEXT STAGE, then more docker build
# arguments. The stage STAGE runs again; its log is the evidence.
build() {
    local name=$1 file=$2 context=$3 stage=$4
    shift 4
    local log="$work/https-$name-run$run.log"
    echo "build $name: $file, the stage $stage again" | tee -a "$checklog"
    if ! docker build --progress=plain --no-cache-filter "$stage" -f "$repo/$file" \
        -t "tumult-proof-https-$name:run$run" "$@" "$repo/$context" >"$log" 2>&1; then
        echo "FAIL the build of $name ended with an error; see $log" | tee -a "$checklog"
        return 1
    fi
}

https_part() {
    local status=0 name
    local names=(tumult tumultd demo-app demo-traffic labs)
    build tumult docker/Dockerfile.tumult . runtime || status=1
    build tumultd docker/Dockerfile.tumultd . runtime || status=1
    build demo-app docker/Dockerfile.demo-app . runtime || status=1
    build demo-traffic docker/Dockerfile.demo-traffic . runtime || status=1
    # The labs image takes tumult from the image just built.
    build labs labs/engine/Dockerfile . runtime \
        --build-arg "TUMULT_IMAGE=tumult-proof-https-tumult:run$run" \
        --build-context "kit=$repo/labs/kit" --build-context "chaos=$repo/chaos-lab" \
        --build-context "perf=$repo/perf-lab" --build-context "dr=$repo/dr-lab" \
        --build-context "resilience=$repo/resilience-lab" || status=1
    if [[ "${PROOF_FORECASTD:-0}" == 1 ]]; then
        names+=(forecastd)
        build forecastd forecastd/Dockerfile forecastd build --target build || status=1
    fi
    if ! python3 -B "$here/check.py" https "$work"/https-*-run"$run".log | tee -a "$checklog"; then
        status=1
    fi
    for name in "${names[@]}"; do
        docker image rm "tumult-proof-https-$name:run$run" >/dev/null 2>&1 \
            || echo "no image tumult-proof-https-$name:run$run to remove"
    done
    return "$status"
}

# ── pull ───────────────────────────────────────────────────────

# The newest release of CHANGELOG.md: its first heading with a date.
newest_release() {
    sed -n 's/^## \[\([0-9]*\.[0-9]*\.[0-9]*\)\] - [0-9-]*$/\1/p' "$repo/CHANGELOG.md" | head -1
}

project=tumult-demo
tag="${PROOF_TAG:-v$(newest_release)}"
clone="$work/clone-run$run"

# Whether the host can take the stack: no project tumult-demo in the way.
ready() {
    [[ -n "$(docker ps -aq --filter "label=com.docker.compose.project=$project")$(docker volume ls -q --filter "label=com.docker.compose.project=$project")" ]] \
        || return 0
    [[ "${PROOF_REPLACE:-0}" == 1 ]] && return 0
    echo "the project $project has containers or volumes; PROOF_REPLACE=1 removes them with their data"
    return 1
}

# Remove the project with its data, whatever state it is in.
remove() {
    local volumes
    # The demo file needs the token of tumult-mcp to load; down uses none.
    TUMULT_MCP_TOKEN=down docker compose -p "$project" -f "$repo/docker/docker-compose.demo.yml" \
        --profile forecast down -v --remove-orphans >/dev/null 2>&1 \
        || echo "compose down of $project ended with an error"
    volumes="$(docker volume ls -q --filter "label=com.docker.compose.project=$project")"
    [[ -n "$volumes" ]] || return 0
    # shellcheck disable=SC2086 # one volume name per word
    docker volume rm $volumes >/dev/null || echo "could not remove the volumes: $volumes"
}

finish() {
    local status=$?
    if [[ -f "$clone/.env" ]]; then
        docker compose --env-file "$clone/.env" -p "$project" \
            -f "$clone/docker/docker-compose.demo.yml" -f "$clone/docker/docker-compose.kronika.yml" \
            -f "$clone/docker/docker-compose.labs.yml" logs --no-color \
            >"$work/compose-run$run.log" 2>&1 || echo "no logs of the stack"
    fi
    remove
    rm -rf "$clone"
    exit "$status"
}

pull_part() {
    local version
    ready || exit 2
    trap finish EXIT
    remove
    git clone -q "$repo" "$clone"
    git -C "$clone" -c advice.detachedHead=false checkout -q "$tag"
    version="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$clone/Cargo.toml" | head -1)"
    if [[ "$tag" != "v$version" ]]; then
        echo "the tag $tag holds the version $version: PROOF_TAG must be the tag of its version"
        exit 2
    fi
    if ! grep -q '^build_images()' "$clone/scripts/demo-up.sh"; then
        # A release before the start script pulled: its start script, compose
        # files and the rest go together, so the clone takes the whole tree
        # of this checkout, which still has the version of the tag.
        head="$(git -C "$repo" rev-parse HEAD)"
        git -C "$clone" -c advice.detachedHead=false checkout -q "$head"
        version="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$clone/Cargo.toml" | head -1)"
        if [[ "$tag" != "v$version" ]]; then
            echo "$tag has the old start script and this checkout holds the version $version: run the pull part on a release that has the new one"
            exit 2
        fi
        git -C "$clone" tag -f "$tag" HEAD >/dev/null
        echo "$tag has the old start script: the clone is at the commit of this checkout, with the version of $tag, and the tag moved onto it (in the clone only)" \
            | tee -a "$checklog"
    fi
    echo "sh scripts/demo-up.sh --start-only in a clean clone at $tag" | tee -a "$checklog"
    if ! (cd "$clone" && sh scripts/demo-up.sh --start-only) >"$work/pull-run$run.log" 2>&1; then
        echo "FAIL the start ended with an error; see $work/pull-run$run.log" | tee -a "$checklog"
        exit 1
    fi
    python3 -B "$here/check.py" pull --log "$work/pull-run$run.log" --version "$version" \
        --clone "$clone" | tee -a "$checklog"
    return "${PIPESTATUS[0]}"
}

if [[ "$part" == https ]]; then
    https_part
else
    pull_part
fi
