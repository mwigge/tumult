#!/bin/sh
# The stand-in worker of a rehearsal: the one program the plugin starts in
# the background. Started as AREA_DIR BEAT_MS LIFE_S it is the watchdog,
# which starts itself again with a fourth argument, beat, as the beat. See
# rehearsal_watch and rehearsal_beat in beat.sh.
#
# Usage: sh rehearsal-worker.sh AREA_DIR BEAT_MS LIFE_S [beat]
set -eu

. "$(dirname "$0")/../../lib/session.sh"
. "$(dirname "$0")/beat.sh"

if [ "${4:-}" = "beat" ]; then
    rehearsal_beat "$1" "$2" "$3"
    exit 0
fi
rehearsal_watch "$0" "$1" "$2" "$3"
