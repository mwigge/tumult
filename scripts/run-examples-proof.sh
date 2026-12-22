#!/usr/bin/env bash
# Runs the experiments and the GameDays of the proof `examples-proof`, each as
# a user runs it: with no tool policy file, so a step that needs an entry
# fails the proof. Two exceptions, each with a policy file in a home folder of
# its own:
#
# - ssh-remote runs commands on another host. The script reads the
#   `tumult tools allow-step` commands from the page of the example and runs
#   them first, so the page is proven too.
# - The stress steps use the stress image of the operator when the default one
#   can not run on this machine. It picks its code by CPU model, and stops
#   with SIGILL on a virtual machine where AVX-512 can not run.
#
# Usage, from the root of the repository, with the lab up:
#   TUMULT=target/release/tumult scripts/run-examples-proof.sh WORK_DIR
#
# WORK_DIR must exist. A run that ends non-zero does not stop the script:
# scripts/check-proof-journals.py reads every journal afterwards.
set -euo pipefail

TUMULT="${TUMULT:?TUMULT must name the tumult binary}"
WORK="${1:?usage: run-examples-proof.sh WORK_DIR}"
SSH_PAGE=docs/plugins/tumult-ssh.md
STRESS_SCRIPT=plugins/tumult-pumba/actions/stress-container.sh
LAB_STRESS_IMAGE=tumult-sshd:lab

# The home folder of a run that needs a policy file, for its owner only.
own_home() {
    mkdir -p "$WORK/$1/.tumult"
    chmod 700 "$WORK/$1" "$WORK/$1/.tumult"
    echo "$WORK/$1"
}

# Run each allow-step command of the page of ssh-remote, in the home $1.
allow_the_ssh_steps() {
    local commands
    commands="$(grep '^tumult tools allow-step examples/ssh-remote\.toon ' "$SSH_PAGE")" || {
        echo "error: $SSH_PAGE names no allow-step command for examples/ssh-remote.toon" >&2
        exit 1
    }
    while read -r _ _ _ file activity; do
        HOME="$1" "$TUMULT" tools allow-step "$file" "$activity" < /dev/null
    done <<< "$commands"
}

# Whether the default stress image of tumult-pumba runs on this machine.
default_stress_image_runs() {
    local image
    image="$(sed -n 's/^STRESS_IMAGE="${TUMULT_STRESS_IMAGE:-\(.*\)}"$/\1/p' "$STRESS_SCRIPT")"
    [ -n "$image" ] || {
        echo "error: $STRESS_SCRIPT names no default stress image" >&2
        exit 1
    }
    docker run --rm --entrypoint /stress-ng "$image" \
        --cpu 2 --vm 1 --vm-bytes 64M --timeout 3s < /dev/null
}

# The variables of the run of a file that stresses a container.
stress_env=()
if ! default_stress_image_runs; then
    echo "the default stress image does not run here: the stress steps use $LAB_STRESS_IMAGE"
    stress_home="$(own_home stress-home)"
    printf 'images[1]: "%s"\n' "$LAB_STRESS_IMAGE" > "$stress_home/.tumult/tools.toon"
    chmod 600 "$stress_home/.tumult/tools.toon"
    stress_env=("HOME=$stress_home" "TUMULT_STRESS_IMAGE=$LAB_STRESS_IMAGE")
fi

mkdir -p examples/recorded
python3 scripts/check-proof-journals.py --proof examples-proof \
    --list examples/expectations.json > "$WORK/experiments"
while read -r file; do
    name="${file%.toon}"
    journal="examples/recorded/$name.journal.toon"
    # The journal in the checkout is removed first, so the gate cannot read
    # one that this run did not write.
    rm -f "$journal"
    run=("$TUMULT" run "examples/$file" --journal-path "$journal" --no-ingest)
    case "$name" in
        # These change the machine, /etc/hosts and the loopback interface, so
        # they run as root.
        dns-redirect-chaos | network-latency)
            run=(sudo -E env "PATH=$PATH" "${run[@]}")
            ;;
        ssh-remote)
            ssh_home="$(own_home ssh-home)"
            allow_the_ssh_steps "$ssh_home"
            run=(env "HOME=$ssh_home" "${run[@]}")
            ;;
        api-saturation)
            run=(env "${stress_env[@]}" "${run[@]}")
            ;;
    esac
    echo "::group::$name"
    "${run[@]}" < /dev/null || echo "$name ended with exit code $?"
    echo "::endgroup::"
done < "$WORK/experiments"

# A GameDay writes its journal next to its definition.
for gameday in gamedays/*.gameday.toon; do
    rm -f "${gameday%.toon}.journal.toon"
    echo "::group::$gameday"
    env "${stress_env[@]}" "$TUMULT" gameday run "$gameday" < /dev/null \
        || echo "$gameday ended with exit code $?"
    echo "::endgroup::"
done
