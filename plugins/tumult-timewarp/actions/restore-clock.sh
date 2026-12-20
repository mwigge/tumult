#!/bin/sh
# restore-clock — rollback for the clock-skew actions.
#
# The skew actions are deliberately non-persistent:
#   * skew-clock uses libfaketime, which affects only the wrapped process and
#     evaporates when that process exits — there is no host clock to restore.
#   * advance-clock-past-cert-expiry / token-ttl never touch any system clock;
#     they only write temp cert/token state and a marker file.
# So this rollback simply removes the temp cert/token state. A faketime helper
# needs no cleanup: it exits with the command it wrapped, leaving no host state.
# Always exits 0.
#
# It takes no argument.
set -eu

# The files of the clock actions live in the folder that Tumult gives
# each run, under a fixed name.
STATE_DIR="${TUMULT_RUN_DIR:?Tumult gives each run a folder in TUMULT_RUN_DIR}/timewarp"

if [ -d "${STATE_DIR}" ]; then
    rm -f "${STATE_DIR}/timewarp.key" "${STATE_DIR}/timewarp.crt" \
          "${STATE_DIR}/cert-result.txt" "${STATE_DIR}/token-result.txt"
    rmdir "${STATE_DIR}" 2>/dev/null || true
fi

echo "timewarp: clock state restored (faketime is per-process; no host clock was changed)"
