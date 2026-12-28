#!/bin/sh
# Start the demo stack of Tumult and say where it is: the demo system,
# Krönika (the web UI of Tumult), SigNoz and the learn labs, as one compose
# project.
#
# Usage:
#   make demo          (or: sh scripts/demo-up.sh)   pull or build, start, print the addresses
#   make demo-stop     stop the stack and keep its data
#   make demo-reset    delete all the data and start again (sh scripts/demo-up.sh --reset):
#                      the way back in when a password is lost
#   make demo-down     stop the stack and delete all its data
#   make ui, ui-down and ui-reset are the same as demo, demo-stop and demo-reset.
#
# install.sh runs it in two parts, so the addresses are in its last lines:
#   sh scripts/demo-up.sh --start-only   write .env and start the stack
#   sh scripts/demo-up.sh --hints        print the addresses and what to try
# The hints show the passwords of a new demo anywhere: they are no secret.
# They show a DEMO_PASSWORD or a SIGNOZ_PASSWORD of your own on a terminal
# only, and never a password that Krönika refuses.
# make demo-check runs `sh scripts/demo-up.sh --check`: delete all the data,
# as --reset does, start the stack and make the token of tumult-mcp. No
# warm-up, no dashboards and no hints: the check runs the sweep itself.
#
# The images of tumult, tumultd and tumult-mcp: a clean clone at the tag of
# its version (v3.1.1 for the version 3.1.1 of Cargo.toml) pulls the ones of
# that release from ghcr.io/mwigge, and builds only the images that no
# release has. Any other tree builds every image from source, and so does
# TUMULT_BUILD=1. The script says which way it goes, and why.
#
# The stack is docker/docker-compose.demo.yml,
# docker/docker-compose.kronika.yml and docker/docker-compose.labs.yml, the
# compose project tumult-demo. .env
# holds its settings. DEMO_PASSWORD there is the password of every person of
# a new demo: admin, learner, reviewer, second-admin and bob. Without it, it
# is admin. The two tokens KRONIKA_* are generated here when they are missing
# or empty, and kept when they are set. A second clone on the same machine
# goes on with the data that is there: Krönika takes the token of its .env,
# and the people keep their passwords. TUMULT_MCP_DAEMON_TOKEN
# is the token tumult-mcp sends the journals of its runs to Krönika with:
# once tumultd is up, this script asks it for an operator token, and asks
# again when tumultd no longer knows the token of .env. .env also keeps
# SIGNOZ (1, the default, or 0: no SigNoz) and COMPOSE_PROFILES. A value of
# the command line goes into .env, so the next start and docker compose by
# hand use it too. COMPOSE_PROFILES= make demo switches every profile off, and
# takes its container away. SIGNOZ_EMAIL and SIGNOZ_PASSWORD are the account of SigNoz:
# admin@tumult.local and Tumult-local-1, unless .env names others. These are
# credentials for a local demo only.
#
# Each host port of the stack is a setting of .env, such as
# DEMO_POSTGRES_PORT (.env.example names them all). Before it deletes or
# builds anything, each start checks that every host port of the stack is
# free, and stops with one message that names each taken port, its holder
# and the fix.

set -eu

cd "$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"

ENV_FILE=.env
COMPOSE="docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml"
# The memory limits of the stack in MiB, as the compose files set them:
# every service that starts by default, SigNoz of them, and forecastd of
# the profile forecast. A test keeps them equal to the compose files.
LIMITS_MIB=11264
SIGNOZ_MIB=3584
FORECAST_MIB=2048
# The services of SigNoz, which SIGNOZ=0 leaves out: the UI, its database
# and its collector.
SIGNOZ_SERVICES="signoz signoz-clickhouse signoz-ingester"
# The service of each profile that starts one, as profile:service. A test
# keeps it equal to the compose files.
PROFILE_SERVICES="forecast:forecastd dynatrace-stand-in:dynatrace-stand-in incident-stand-ins:incident-stand-ins"
# The volumes of the SigNoz of Tumult 3.1.3 and before. The one of today can
# not read them, so it starts with volumes of its own.
OLD_SIGNOZ_VOLUMES="tumult-demo_signoz-clickhouse-data tumult-demo_signoz-data"
# How long the start waits for tumultd to answer: tries, 2 seconds apart.
DAEMON_TRIES=60
# Where each release publishes the images of tumult, tumultd and
# tumult-mcp: for linux/amd64, and for linux/arm64 too from 3.1.1 on.
REGISTRY=ghcr.io/mwigge

MODE="${1:-all}"
case "$MODE" in
    all|--start-only|--hints|--reset|--check) ;;
    *) echo "Usage: $0 [--start-only|--hints|--reset|--check]" >&2; exit 2 ;;
esac

# The volume of the data of Krönika, by its labels.
KRONIKA_DATA="--filter label=com.docker.compose.project=tumult-demo --filter label=com.docker.compose.volume=tumult-kronika-data"
# The password of every person of a new demo, unless .env has another one.
DEFAULT_PASSWORD=admin
# The account of SigNoz, as compose has it. SigNoz refuses a short password.
DEFAULT_SIGNOZ_EMAIL=admin@tumult.local
DEFAULT_SIGNOZ_PASSWORD=Tumult-local-1

# tumult-mcp gets the token of .env, and the people the password of .env.
# Compose would take one of the caller's shell first.
unset TUMULT_MCP_DAEMON_TOKEN DEMO_PASSWORD

value() { sed -n "s/^$1=//p" "$ENV_FILE" | tail -1; }

# The value of the setting $1, or the default $2: the shell of the caller
# first, then .env, as compose reads them.
setting() {
    eval "given=\${$1:-}"
    [ -n "$given" ] || given="$(value "$1")"
    echo "${given:-$2}"
}

# SIGNOZ and COMPOSE_PROFILES: the command line first, then .env.
read_settings() {
    SIGNOZ="${SIGNOZ:-$(value SIGNOZ)}"
    SIGNOZ="${SIGNOZ:-1}"
    COMPOSE_PROFILES="${COMPOSE_PROFILES-$(value COMPOSE_PROFILES)}"
    case "$SIGNOZ" in
        0|1) ;;
        *) echo "SIGNOZ is '$SIGNOZ', and it can be 1 (start SigNoz) or 0 (leave it out). Correct it on the command line or in $ENV_FILE." >&2; exit 2 ;;
    esac
    case "$COMPOSE_PROFILES" in
        *[!A-Za-z0-9_,-]*)
            echo "COMPOSE_PROFILES must be names of profiles with commas between them, not '$COMPOSE_PROFILES'." >&2
            exit 2
            ;;
    esac
    export SIGNOZ COMPOSE_PROFILES
}

# DEMO_PASSWORD: .env, else the default. Compose, JSON and this script read
# the signs it may have in one way.
read_password() {
    DEMO_PASSWORD="$(value DEMO_PASSWORD)"
    DEMO_PASSWORD="${DEMO_PASSWORD:-$DEFAULT_PASSWORD}"
    case "$DEMO_PASSWORD" in
        *[!A-Za-z0-9._~@%+=:,/-]*)
            echo "DEMO_PASSWORD in $ENV_FILE can have letters from a to z, digits and these signs: . _ ~ @ % + = : , / -  Change it there, then run the command again." >&2
            exit 2
            ;;
    esac
}

# Krönika lets people in with a short password only in the environment demo,
# and does not start with that sign-in anywhere else. Say so before a build.
check_sign_in_rules() {
    environment="$(setting TUMULT_ENVIRONMENT demo)"
    if [ "$(setting KRONIKA_DEMO_SIGN_IN 1)" != 0 ]; then
        [ "$environment" != demo ] || return 0
        echo "TUMULT_ENVIRONMENT is '$environment', and the simple sign-in of the demo works in the environment demo only. Take TUMULT_ENVIRONMENT out of $ENV_FILE and of your shell. To keep the name, set KRONIKA_DEMO_SIGN_IN=0 in $ENV_FILE and a DEMO_PASSWORD of 12 characters or more: each person then sets a new password at the first sign-in." >&2
        exit 2
    fi
    [ "${#DEMO_PASSWORD}" -lt 12 ] || return 0
    echo "KRONIKA_DEMO_SIGN_IN is 0, so Krönika wants passwords of 12 characters or more. Set a longer DEMO_PASSWORD in $ENV_FILE, or take KRONIKA_DEMO_SIGN_IN out." >&2
    exit 2
}

# One line for the .env of an older demo: the keys it has for the
# passwords of the people, which nothing reads any more.
say_old_keys() {
    old=""
    for key in KRONIKA_BOOTSTRAP_ADMIN_PASSWORD LAB_LEARNER_PASSWORD LAB_REVIEWER_PASSWORD DEMO_SECOND_ADMIN_PASSWORD; do
        [ -z "$(value "$key")" ] || old="$old, $key"
    done
    [ -n "$old" ] || return 0
    echo "These keys of $ENV_FILE are not read any more, and you can delete them: ${old#, }. DEMO_PASSWORD is the one password of a new demo."
}

# Ask tumultd inside its container: ask TOKEN METHOD PATH [BODY]. The token
# goes on stdin, so no argument list of a process holds it. Prints the body
# of the answer, and fails on an HTTP error.
ask() {
    ask_token=$1
    shift
    if [ $# -ge 3 ]; then
        printf 'Authorization: Bearer %s\n' "$ask_token" \
            | $COMPOSE exec -T tumultd curl -sf -H @- -H 'content-type: application/json' -X "$1" -d "$3" "http://localhost:4318$2"
        return
    fi
    printf 'Authorization: Bearer %s\n' "$ask_token" \
        | $COMPOSE exec -T tumultd curl -sf -H @- -X "$1" "http://localhost:4318$2"
}

if [ "$MODE" != "--hints" ]; then

command -v docker >/dev/null 2>&1 || { echo "Docker is not installed, and the demo runs in it. Install it from https://docs.docker.com/get-docker/, then run make demo again." >&2; exit 1; }
docker info >/dev/null 2>&1 || { echo "Docker is installed, but it does not answer. Start it: open Docker Desktop, or run 'colima start', or on Linux 'sudo systemctl start docker'. If it runs, you may not have the right to use it: 'docker info' says why. Then run make demo again." >&2; exit 1; }
# The labs image builds with a second build context, which needs Buildx.
docker buildx version >/dev/null 2>&1 || {
    echo "Your Docker has no Buildx, and the demo needs it to build its images. Install the Buildx plugin (Docker Desktop has it), and check it with: docker buildx version. Then run make demo again." >&2
    exit 1
}

secret() { head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n'; }
# Set KEY to VALUE in .env. The values are hex, letters, commas and dashes
# only, so they are safe in the sed expression. .env holds the password of
# admin and the tokens, so only its owner may read it, and a rewrite keeps
# it so.
set_value() {
    if ! grep -q "^$1=" "$ENV_FILE"; then
        printf '%s=%s\n' "$1" "$2" >> "$ENV_FILE"
        return 0
    fi
    [ "$(value "$1")" != "$2" ] || return 0
    (umask 077 && sed "s|^$1=.*|$1=$2|" "$ENV_FILE" > "$ENV_FILE.tmp")
    mv "$ENV_FILE.tmp" "$ENV_FILE"
    chmod 600 "$ENV_FILE"
}
# Set KEY to VALUE in .env unless it has a value already.
set_if_empty() {
    [ -z "$(value "$1")" ] || return 0
    set_value "$1" "$2"
    echo "Generated $1 in $ENV_FILE"
}

# A first start of this clone where the machine holds the data of an earlier
# demo, of another clone: say that the start goes on with it.
say_other_data() {
    data="$(docker volume ls -q $KRONIKA_DATA | head -1)"
    [ -n "$data" ] || return 0
    echo "This machine has the data of an earlier demo (the volume $data), and this start goes on with it: its runs, its people and their passwords. To delete it and start with a new demo: make demo-reset"
}

# Start the stack, and say what helps when Krönika does not know the token
# of .env: its health check asks with it, so nothing after Krönika starts.
start_stack() {
    if $COMPOSE up -d "$@"; then
        return 0
    fi
    me="$(ask "$(value KRONIKA_BOOTSTRAP_TOKEN)" GET /api/me)" || exit 1
    case "$me" in
        *'"authenticated":false'*)
            echo "Krönika runs, but its data does not take KRONIKA_BOOTSTRAP_TOKEN of $ENV_FILE: the user admin is disabled or is no admin any more, or the token was revoked. The rest of the demo can not start. Nothing is deleted. To delete all the data of the demo and start again: make demo-reset" >&2
            ;;
    esac
    exit 1
}

# An old Krönika, from before 3.1.0, is the compose project
# tumult-kronika. It has the container names and the ports 14317 and 14318
# of this stack, so this stack cannot start next to it. Stop it and keep
# its data.
stop_old_kronika() {
    [ -n "$(docker ps -aq --filter label=com.docker.compose.project=tumult-kronika)" ] || return 0
    echo "Stopping the old Krönika (compose project tumult-kronika): it has the ports and names of this stack."
    docker compose --env-file .env -p tumult-kronika -f docker/docker-compose.kronika.yml --profile forecast down
    volumes="$(docker volume ls -q --filter label=com.docker.compose.project=tumult-kronika | tr '\n' ' ')"
    volumes="${volumes% }"
    [ -n "$volumes" ] || return 0
    echo "Its data stays in its volumes. To delete it: docker volume rm $volumes"
}

# Take away the container of each profile that is not chosen now. Compose
# leaves it running: to `up` it is a service that is not asked for. Its
# volumes stay.
stop_unchosen_profiles() {
    for entry in $PROFILE_SERVICES; do
        profile="${entry%%:*}"
        service="${entry#*:}"
        case ",$COMPOSE_PROFILES," in *",$profile,"*) continue ;; esac
        there="$(docker ps -aq --filter label=com.docker.compose.project=tumult-demo --filter "label=com.docker.compose.service=$service")"
        [ -n "$there" ] || continue
        echo "Taking $service away: the profile $profile is off now. Its data stays."
        $COMPOSE --profile "$profile" rm --stop --force "$service"
    done
}

# The old volumes of SigNoz that are still on this machine, on one line.
old_signoz_volumes() {
    for volume in $OLD_SIGNOZ_VOLUMES; do
        docker volume ls -q --filter "name=$volume" | grep -Fx "$volume" || true
    done | tr '\n' ' '
}

# Say that SigNoz starts with no data after the move to its new version, and
# that the old data is kept.
say_signoz_is_new() {
    volumes="$(old_signoz_volumes)"
    volumes="${volumes% }"
    [ -n "$volumes" ] || return 0
    echo "SigNoz has a new version here, and it can not read the data of the old one. So its traces, metrics and account start new. Krönika keeps all its data."
    echo "The old data of SigNoz stays in its volumes, and nothing reads it. To delete it: docker volume rm $volumes"
}

# Give Krönika a key to read SigNoz with (docker/signoz/read-key.sh), unless
# it has one that SigNoz takes. The key goes from pipe to pipe into the
# volume of Krönika, for its user only: it is in no argument list, no log
# and not in .env. The daemon reads the file each time, so it needs no
# restart.
connect_signoz() {
    [ "$SIGNOZ" = 1 ] || return 0
    at="http://localhost:$(setting SIGNOZ_PORT 3301)"
    held="$($COMPOSE exec -T tumultd cat /data/keys/signoz </dev/null 2>/dev/null)" || held=""
    if [ -n "$held" ] && printf '%s\n' "$held" | bash docker/signoz/read-key.sh --check "$at"; then
        echo "Krönika has its key to read SigNoz."
        return 0
    fi
    key="$(SIGNOZ_EMAIL="$(setting SIGNOZ_EMAIL "$DEFAULT_SIGNOZ_EMAIL")" SIGNOZ_PASSWORD="$(setting SIGNOZ_PASSWORD "$DEFAULT_SIGNOZ_PASSWORD")" bash docker/signoz/read-key.sh "$at")" || return 1
    printf '%s\n' "$key" | $COMPOSE exec -T tumultd sh -c 'umask 077 && mkdir -p /data/keys && cat > /data/keys/signoz.new && mv /data/keys/signoz.new /data/keys/signoz' || {
        echo "The key to read SigNoz could not be written into the volume of Krönika." >&2
        return 1
    }
    echo "Krönika got a key to read SigNoz, with the role signoz-viewer."
}

# SigNoz takes a password of 12 characters or more, with an upper case
# letter, a lower case letter, a digit and a sign, and does not start with
# another one.
check_signoz_password() {
    [ "$SIGNOZ" = 1 ] || return 0
    password="$(setting SIGNOZ_PASSWORD "$DEFAULT_SIGNOZ_PASSWORD")"
    strong=1
    [ "${#password}" -ge 12 ] || strong=0
    case "$password" in *[A-Z]*) ;; *) strong=0 ;; esac
    case "$password" in *[a-z]*) ;; *) strong=0 ;; esac
    case "$password" in *[0-9]*) ;; *) strong=0 ;; esac
    case "$password" in *[!A-Za-z0-9]*) ;; *) strong=0 ;; esac
    [ "$strong" = 0 ] || return 0
    echo "SigNoz does not start with the SIGNOZ_PASSWORD of $ENV_FILE. It needs 12 characters or more, with an upper case letter, a lower case letter, a digit and a sign such as a dash. Correct it, or delete the line: the password is then $DEFAULT_SIGNOZ_PASSWORD." >&2
    exit 2
}

# What each host port of the stack is for, and the setting of .env that
# moves it: by service and port in the container. A test keeps it equal to
# the compose files.
port_use() {
    case "$1:$2" in
        demo-postgres:5432) echo "DEMO_POSTGRES_PORT the database of the demo app" ;;
        demo-app:8080) echo "DEMO_APP_PORT the demo app" ;;
        demo-sshd:22) echo "DEMO_SSH_PORT the SSH target of the demo" ;;
        signoz:8080) echo "SIGNOZ_PORT SigNoz, traces and metrics" ;;
        dynatrace-stand-in:8080) echo "DYNATRACE_STAND_IN_PORT the stand-in for Dynatrace, which is not Dynatrace" ;;
        incident-stand-ins:8080) echo "INCIDENT_STAND_INS_PORT the stand-ins for PagerDuty and incident.io, which are neither" ;;
        tumult-collector:8888) echo "COLLECTOR_METRICS_PORT the metrics of the collector" ;;
        tumult-mcp:3100) echo "TUMULT_MCP_PORT Tumult MCP" ;;
        tumultd:4317) echo "KRONIKA_HOST_GRPC_PORT OTLP gRPC of Krönika" ;;
        tumultd:4318) echo "KRONIKA_HOST_HTTP_PORT Krönika, the web UI of Tumult" ;;
        labs:8000) echo "LABS_PORT the learn labs" ;;
    esac
}

# The host ports of the stack as this start starts it: the compose config
# with the .env and the profiles of this start, so no list here can drift.
# One line each: the port, its address, the service and the port in the
# container.
stack_ports() {
    config="$($COMPOSE config --format json)" || return 1
    printf '%s\n' "$config" | python3 -c '
import json
import sys

services = json.load(sys.stdin).get("services") or {}
for name, service in sorted(services.items()):
    for port in service.get("ports") or []:
        if port.get("published"):
            print(port["published"], port.get("host_ip") or "127.0.0.1", name, port["target"])
'
}

# Whether a program on this machine holds the port $2 of the address $1: a
# bind fails, or it takes a connection. On macOS a bind to 127.0.0.1 works
# next to a program that listens on every address.
host_holds() {
    python3 - "$1" "$2" <<'PY'
import socket
import sys

address, port = sys.argv[1], int(sys.argv[2])
with socket.socket() as probe:
    # Docker binds over a connection that waits in TIME_WAIT, and so does this.
    probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    try:
        probe.bind((address, port))
    except OSError:
        sys.exit(0)
with socket.socket() as probe:
    probe.settimeout(1)
    sys.exit(0 if probe.connect_ex((address, port)) == 0 else 1)
PY
}

# Who holds the port $1 of the address $2: "name|project" of a running
# container of $containers, "host" for a program on this machine, or
# nothing when the port is free for this start. A container of this stack
# holds its own port, and the start replaces it; an old Krönika stops
# before the start.
port_holder() {
    found="$(printf '%s\n' "$containers" | awk -F'|' -v port=":$1->" '
        !index($3, port) { next }
        $2 == "tumult-demo" || $2 == "tumult-kronika" { ours = 1; next }
        { print $1 "|" $2; other = 1; exit }
        END { if (ours && !other) print "ours" }')"
    case "$found" in
        ours) return 0 ;;
        ?*) echo "$found"; return 0 ;;
    esac
    if host_holds "$2" "$1"; then
        echo host
    fi
}

# The lines of the message of check_ports for the port $1 of the address
# $2, of the service $3 with the port $4 in the container, that $5 holds.
taken_port() {
    use="$(port_use "$3" "$4")"
    printf '\n  %s:%s for %s, %s\n' "$2" "$1" "$3" "${use#* }"
    case "$5" in
        host)
            echo "    Held by a program on this machine, not by a container."
            echo "    Free it: stop that program. This names it: lsof -nP -iTCP:$1 -sTCP:LISTEN"
            ;;
        *"|")
            echo "    Held by the container ${5%|}."
            echo "    Free it: docker stop ${5%|}"
            ;;
        *)
            echo "    Held by the container ${5%%|*} of the compose project ${5#*|}."
            echo "    Free it: docker stop ${5%%|*}"
            ;;
    esac
    echo "    Or move it: set ${use%% *} to a free port in $(pwd)/$ENV_FILE"
}

# Stop before anything is deleted or built when a host port of the stack
# is taken, with one message: each taken port, what it is for, its holder
# and the fix. The start moves no port by itself, but Krönika above: the
# addresses change, so the user chooses.
check_ports() {
    if ! python3 -c '' >/dev/null 2>&1; then
        echo "python3 does not run here, so the start does not check the ports of the stack first." >&2
        return 0
    fi
    ports="$(stack_ports)" || {
        echo "docker compose could not read the stack with the values of $ENV_FILE: see the lines above." >&2
        exit 1
    }
    containers="$(docker ps --format '{{.Names}}|{{.Label "com.docker.compose.project"}}|{{.Ports}}')"
    report=""
    count=0
    while read -r port address service target; do
        [ -n "$port" ] || continue
        # SIGNOZ=0 starts no SigNoz, so its port stays free.
        [ "$service" != signoz ] || [ "$SIGNOZ" = 1 ] || continue
        held="$(port_holder "$port" "$address")"
        [ -n "$held" ] || continue
        count=$((count + 1))
        report="$report$(taken_port "$port" "$address" "$service" "$target" "$held")
"
    done <<EOF
$ports
EOF
    [ "$count" -gt 0 ] || return 0
    what="$count ports it needs are taken"
    [ "$count" -gt 1 ] || what="a port it needs is taken"
    {
        echo "The demo stack cannot start: $what. Nothing is deleted or built."
        printf '%s' "$report"
        echo ""
        echo "Then run the command again. The addresses it prints follow the ports in .env."
    } >&2
    exit 1
}

# MiB in GB (1024 MiB), with one decimal, as Docker counts. It rounds to the
# nearest tenth, as the README does.
gb() { echo "$((($1 * 10 + 512) / 1024 / 10)).$((($1 * 10 + 512) / 1024 % 10))"; }

warn_memory() {
    need=$LIMITS_MIB
    [ "$SIGNOZ" = 1 ] || need=$((need - SIGNOZ_MIB))
    case ",$COMPOSE_PROFILES," in
        *,forecast,*) need=$((need + FORECAST_MIB)) ;;
    esac
    have="$(docker info --format '{{.MemTotal}}' 2>/dev/null)" || have=""
    case "$have" in
        ""|*[!0-9]*)
            echo "Could not read how much memory Docker has. The memory limits of this stack add up to $(gb "$need") GB." >&2
            return 0
            ;;
    esac
    have=$((have / 1048576))
    [ "$have" -lt "$need" ] || return 0
    echo "Warning: the demo may use up to $(gb "$need") GB of memory, and Docker has $(gb "$have") GB. When it runs out, a part of the demo stops or a page stays empty." >&2
    if [ "$SIGNOZ" = 1 ]; then
        echo "  Give Docker more memory, or start without SigNoz ($(gb $((need - SIGNOZ_MIB))) GB): SIGNOZ=0 make demo" >&2
        return 0
    fi
    echo "  Give Docker more memory." >&2
}

wait_for_daemon() {
    tries=0
    until ask "$(value KRONIKA_BOOTSTRAP_TOKEN)" GET /healthz >/dev/null 2>&1; do
        tries=$((tries + 1))
        if [ "$tries" -ge "$DAEMON_TRIES" ]; then
            echo "Krönika did not start in $((DAEMON_TRIES * 2)) seconds. Its log says why. Read it with: $COMPOSE logs tumultd" >&2
            exit 1
        fi
        sleep 2
    done
}

# Whether tumultd knows the token $1 as an operator with no environment
# scope. It refuses a journal sent with a scoped token.
operator_token() {
    me="$(ask "$1" GET /api/me)" || return 1
    case "$me" in *'"authenticated":true'*) ;; *) return 1 ;; esac
    case "$me" in *'"role":"operator"'*) ;; *) return 1 ;; esac
    case "$me" in *'"env_scopes":[]'*) ;; *) return 1 ;; esac
}

# The token of tumult-mcp: the user demo-mcp, an operator. A token that
# tumultd knows is kept. Else admin makes the user, or finds the one of an
# earlier start, and gives it a new token; tumult-mcp then starts again to
# read it from .env.
mcp_token() {
    boot="$(value KRONIKA_BOOTSTRAP_TOKEN)"
    token="$(value TUMULT_MCP_DAEMON_TOKEN)"
    if [ -n "$token" ] && operator_token "$token"; then
        return 0
    fi
    user="$(ask "$boot" POST /api/users '{"username":"demo-mcp","role":"operator"}' \
        | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')"
    if [ -z "$user" ]; then
        user="$(ask "$boot" GET /api/users \
            | sed -n 's/.*"id":"\([^"]*\)"[^}]*"username":"demo-mcp".*/\1/p')"
    fi
    if [ -z "$user" ]; then
        echo "Krönika has no user demo-mcp for tumult-mcp, and could not make one. See: $COMPOSE logs tumultd" >&2
        exit 1
    fi
    token="$(ask "$boot" POST /api/tokens "{\"name\":\"demo-mcp\",\"user_id\":\"$user\"}" \
        | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')"
    if [ -z "$token" ]; then
        echo "Krönika made no token for tumult-mcp. See: $COMPOSE logs tumultd" >&2
        exit 1
    fi
    set_value TUMULT_MCP_DAEMON_TOKEN "$token"
    echo "Made an operator token for tumult-mcp: TUMULT_MCP_DAEMON_TOKEN in $ENV_FILE"
    $COMPOSE up -d --no-deps tumult-mcp
}

# The version of the workspace in Cargo.toml, or nothing.
tree_version() {
    [ -f Cargo.toml ] || return 0
    sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([0-9A-Za-z.+-]*\)"$/\1/p' Cargo.toml | head -1
}

# Why this tree builds the images of tumult, tumultd and tumult-mcp
# itself, or nothing when it may pull those of its release. A release
# builds its images from the commit of its tag, so only a clean tree at the
# tag of its version runs them: a tree ahead of the tag, or with local
# changes, holds other code than the images.
build_reason() {
    if [ "${TUMULT_BUILD:-0}" = 1 ]; then
        echo "TUMULT_BUILD=1 asks for it"
        return 0
    fi
    version="$(tree_version)"
    if [ -z "$version" ]; then
        echo "Cargo.toml names no version"
        return 0
    fi
    # No git, no clone or no such tag: each answer is "not the release".
    head="$(git rev-parse -q --verify 'HEAD^{commit}' 2>/dev/null)" || head=""
    tag="$(git rev-parse -q --verify "refs/tags/v$version^{commit}" 2>/dev/null)" || tag=""
    if [ -z "$tag" ] || [ "$head" != "$tag" ]; then
        echo "this tree is not the release $version (HEAD is not the tag v$version)"
        return 0
    fi
    if ! changes="$(git status --porcelain)" || [ -n "$changes" ]; then
        echo "this tree has local changes (see git status)"
    fi
}

# Pull the images of release $1, for the architecture of this machine,
# and give them the names the compose files build them under. A release
# before 3.1.1 has no image for arm64, so the pull fails on Apple silicon.
pull_release() {
    for image in tumult tumultd tumult-mcp; do
        docker pull "$REGISTRY/$image:$1" || return 1
    done
    # Compose takes KRONIKA_IMAGE of the shell first, then the one of .env.
    daemon="${KRONIKA_IMAGE:-$(value KRONIKA_IMAGE)}"
    docker tag "$REGISTRY/tumult:$1" tumult || return 1
    docker tag "$REGISTRY/tumultd:$1" "${daemon:-tumult-kronika:latest}" || return 1
    docker tag "$REGISTRY/tumult-mcp:$1" tumult-mcp:demo || return 1
}

# The services of the list $1 that build here when the images of a
# release are pulled: all but tumultd and tumult-mcp.
local_builds() {
    for service in $1; do
        case "$service" in
            tumultd|tumult-mcp) ;;
            *) printf '%s ' "$service" ;;
        esac
    done
}

# Pull the images of the release of this tree, or build them from it, and
# build the images that no release has: the demo app, its traffic, the SSH
# target, the labs and their targets, and forecastd with its profile.
build_images() {
    reason="$(build_reason)"
    version="$(tree_version)"
    if [ -z "$reason" ]; then
        echo "Pulling the images of release $version: tumult, tumultd and tumult-mcp. This tree is that release; TUMULT_BUILD=1 builds them from this tree instead."
        if pull_release "$version"; then
            echo "Building the images that no release has: the demo app, its traffic, the labs and their targets."
            services="$($COMPOSE config --services)"
            builds="$(local_builds "$services")"
            [ -z "$builds" ] || $COMPOSE build $builds
            return 0
        fi
        reason="the images of release $version could not be pulled for this machine"
    fi
    echo "Building every image of the demo stack from this tree: $reason. The first build takes a long time."
    # tumult-mcp builds FROM the full tumult image, so that one comes first.
    docker build -f docker/Dockerfile.tumult -t tumult .
    $COMPOSE build
}

# The group of the Docker socket, as a container that mounts it sees it:
# the group docker of a Linux host, root on Docker Desktop. docker-proxy
# runs as a user that is not root and joins this group to reach the socket.
socket_group() {
    docker run --rm --entrypoint stat -v /var/run/docker.sock:/var/run/docker.sock \
        tumult-mcp:demo -c %g /var/run/docker.sock
}

FIRST_START=0
if [ ! -f "$ENV_FILE" ]; then
    cp .env.example "$ENV_FILE"
    FIRST_START=1
fi
chmod 600 "$ENV_FILE"
set_if_empty KRONIKA_BOOTSTRAP_TOKEN "kro_demo_seed_$(secret)"
set_if_empty KRONIKA_INGEST_TOKEN "kro_demo_ingest_$(secret)"
read_settings
read_password
check_sign_in_rules
check_signoz_password
say_old_keys
set_value SIGNOZ "$SIGNOZ"
set_value COMPOSE_PROFILES "$COMPOSE_PROFILES"

# The collector of the observability bundle publishes 14317 and 14318 too,
# and answers "404 page not found" where the UI should be. When a container
# of another project holds the port, Krönika takes 24317 and 24318, and
# .env keeps that choice for the next start. An old Krönika gives the port
# back when it stops below.
if [ -z "${KRONIKA_HOST_HTTP_PORT:-}" ] && [ -z "$(value KRONIKA_HOST_HTTP_PORT)" ]; then
    holder="$(docker ps --filter publish=14318 --format '{{.Names}} {{.Label "com.docker.compose.project"}}' 2>/dev/null | head -1)"
    case "$holder" in
        ""|*" tumult-demo"|*" tumult-kronika") ;;
        *)
            echo "Port 14318 is taken by the container '${holder% *}'. Krönika takes port 24318."
            set_if_empty KRONIKA_HOST_HTTP_PORT 24318
            set_if_empty KRONIKA_HOST_GRPC_PORT 24317
            ;;
    esac
fi

check_ports
stop_old_kronika
warn_memory

if [ "$MODE" = "--reset" ] || [ "$MODE" = "--check" ]; then
    echo "Deleting all the data of the demo stack: Krönika, SigNoz and the demo..."
    $COMPOSE --profile forecast --profile dynatrace-stand-in --profile incident-stand-ins down -v --remove-orphans
    for volume in $(old_signoz_volumes); do
        docker volume rm "$volume" >/dev/null
    done
elif [ "$FIRST_START" = 1 ]; then
    say_other_data
fi
[ "$SIGNOZ" = 0 ] || say_signoz_is_new

build_images
set_value DOCKER_SOCKET_GID "$(socket_group)"
stop_unchosen_profiles
echo "Starting the demo stack..."
if [ "$SIGNOZ" = 0 ]; then
    without=""
    for service in $SIGNOZ_SERVICES; do
        without="$without --scale $service=0"
    done
    # shellcheck disable=SC2086 # one word for each option
    start_stack $without
else
    echo "The first start of SigNoz takes a few minutes: it makes its tables."
    start_stack
fi

wait_for_daemon
mcp_token
connect_signoz || echo "  Krönika does not read SigNoz yet: the line above says why. Everything else of the demo works. Run make demo again when SigNoz answers." >&2
[ "$MODE" != "--check" ] || exit 0

echo "Running one fault per domain once, so the dashboards and Krönika have data..."
COMPOSE_DEMO="$COMPOSE" bash scripts/demo-check.sh --mode populate
if [ "$SIGNOZ" = 1 ]; then
    echo "Importing the SigNoz dashboards..."
    SIGNOZ_EMAIL="${SIGNOZ_EMAIL:-$(value SIGNOZ_EMAIL)}" SIGNOZ_PASSWORD="${SIGNOZ_PASSWORD:-$(value SIGNOZ_PASSWORD)}" bash docker/signoz/dashboards/import-dashboards.sh "http://localhost:$(setting SIGNOZ_PORT 3301)" \
        || echo "  (some dashboards are not imported: the lines above say why. Then run 'make dashboards')"
fi

fi

[ "$MODE" != "--start-only" ] || exit 0

read_settings
read_password
# Each address follows the port of .env, as the stack publishes it.
PORT="$(setting KRONIKA_HOST_HTTP_PORT 14318)"
LABS_AT="http://localhost:$(setting LABS_PORT 8088)/"
SIGNOZ_AT="http://localhost:$(setting SIGNOZ_PORT 3301)/"
[ "$SIGNOZ" = 1 ] || SIGNOZ_AT="off (SIGNOZ=0 in .env; SIGNOZ=1 make demo starts it)"

# Whether $1 signs in to Krönika with DEMO_PASSWORD. The password goes on
# stdin, so no argument list of a process holds it.
signs_in() {
    status="$(printf '{"username":"%s","password":"%s"}' "$1" "$DEMO_PASSWORD" \
        | $COMPOSE exec -T tumultd curl -s -o /dev/null -w '%{http_code}' -H 'content-type: application/json' -d @- http://localhost:4318/api/auth/login)" || return 1
    [ "$status" = 200 ]
}

# The people of the demo that Krönika has and that do not sign in with
# DEMO_PASSWORD, with commas between them. One that is not there yet gets
# DEMO_PASSWORD when lab-setup or the seed makes it.
who_keeps_a_password() {
    there="$(ask "$(value KRONIKA_BOOTSTRAP_TOKEN)" GET /api/users)" || return 1
    keep=""
    for person in admin learner reviewer second-admin bob; do
        case "$there" in
            *"\"username\":\"$person\""*) signs_in "$person" || keep="$keep, $person" ;;
        esac
    done
    echo "${keep#, }"
}

# Print the password $1. One that is not the default $2 goes to a terminal
# only, as a log or a pipe may be kept or shared, and $3 says where it is.
show_password() {
    if [ "$1" = "$2" ]; then
        echo "  Password:  $1"
        return 0
    fi
    if [ -t 1 ]; then
        echo "  Password:  $1"
    else
        echo "  Password:  not shown: this output is not a terminal"
    fi
    echo "  $3"
}

# What the hints say about the sign-in: a password only when it works.
sign_in_hint() {
    where="It is DEMO_PASSWORD in $(pwd)/$ENV_FILE."
    if ! keep="$(who_keeps_a_password)"; then
        echo "  Password:  not checked: Krönika does not answer. $where"
        return 0
    fi
    again="$DEFAULT_PASSWORD"
    [ "$DEMO_PASSWORD" = "$DEFAULT_PASSWORD" ] || again="DEMO_PASSWORD of $ENV_FILE"
    case ", $keep," in
        *", admin,"*) echo "  Password:  the one admin has in this demo" ;;
        *) show_password "$DEMO_PASSWORD" "$DEFAULT_PASSWORD" "$where" ;;
    esac
    if [ -z "$keep" ]; then
        echo "  learner, reviewer, second-admin and bob have the same password."
        return 0
    fi
    echo "  Krönika refused DEMO_PASSWORD of $ENV_FILE for: $keep."
    echo "  They were in this demo before, and keep the password they have. Lost it?"
    echo "  'make demo-reset' deletes all the data of the demo, and all people sign in with $again again."
}

# How to sign in to SigNoz. At each start SigNoz gives its account the
# password it is started with, so what this prints is the one it takes.
signoz_hint() {
    [ "$SIGNOZ" = 1 ] || return 0
    where="It is SIGNOZ_PASSWORD in $(pwd)/$ENV_FILE."
    [ -z "${SIGNOZ_PASSWORD:-}" ] || where="It is SIGNOZ_PASSWORD of your shell."
    echo ""
    echo "Sign in to SigNoz, to see the traces and the dashboards of Tumult:"
    echo "  User:      $(setting SIGNOZ_EMAIL "$DEFAULT_SIGNOZ_EMAIL")"
    show_password "$(setting SIGNOZ_PASSWORD "$DEFAULT_SIGNOZ_PASSWORD")" "$DEFAULT_SIGNOZ_PASSWORD" "$where"
}

# After the lines of a start, a blank line comes first.
[ "$MODE" = "--hints" ] || echo ""
cat <<HINTS
The Tumult demo is up: the demo, Krönika, SigNoz and the learn labs, as one stack.

  Krönika, the web UI of Tumult ... http://localhost:$PORT/
  Learn labs, the tour first ...... $LABS_AT
  SigNoz, traces and metrics ...... $SIGNOZ_AT
  Demo app, an order service ...... http://localhost:$(setting DEMO_APP_PORT 8080)/orders
  Tumult MCP (HTTP) ............... http://localhost:$(setting TUMULT_MCP_PORT 3100)/mcp
                                    a token for your own AI agent: make mcp-token

Sign in to Krönika:
  User:      admin
HINTS
sign_in_hint
signoz_hint
cat <<HINTS

The demo runs eight experiments and one GameDay now, and defines three SLOs. The pages fill within
about a minute: docker logs -f tumult-kronika-seed

Try in Krönika:
  Overview, Star Map, Scores, DORA   what the evidence of the demo says
  Runs > New run                     pick 'worker-process kill', env demo: dry run, then start
  Approvals                          approve that run yourself: the demo is not production
  GameDays                           launch 'Q4 Platform Resilience Programme' again, env demo
  SLOs                               three SLOs of api-worker: one met, one with its budget nearly
                                     spent, one draft. Another person activates it: sign in
                                     as bob
  Author                             pick a fault; a wizard writes the experiment file

The runs of the UI happen in the container of Krönika. They reach the demo app
and its databases, and no other container of this machine.

In the learn labs: take the tour first. Its first lesson asks for a run, as an
AI agent does. You approve it in Krönika, as admin. Then open the chaos lab,
run its first lesson, and read the journal checks of the run. That run is
saved in Krönika, in the environment lab: the lesson page links to it.

Sign in as learner to see the runs of the learn labs only.

In production another person approves a run. To try it, take the first lesson
of the tour. Then ask as admin for a run of its experiment in the environment
prod. Sign in as second-admin to approve it.

Walk through every page: https://tumult.rs/guides/platform-walkthrough.html
Stop:    make demo-stop    (keeps the data)
Lab:     make lab-reset LAB=chaos   (starts one lab again, keeps Krönika)
Reset:   make demo-reset   (deletes all the data, starts again)
Delete:  make demo-down    (stops the stack and deletes all its data)

Start here: open $LABS_AT and select Take the tour.
  It asks for your first run. You approve it in Krönika.
  Your first hour, step by step: https://tumult.rs/get-started/first-hour.html
HINTS
