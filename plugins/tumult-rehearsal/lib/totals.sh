#!/bin/sh
# The totals of one run, which hold on every seat: at most 32 areas, 4
# workers, 1024 MiB and 1000 files and folders in its areas, at any depth.
# Source it after rehearsal.sh, in a script that adds a byte, a file, a
# folder or a worker.
#
# A step checks the totals and writes under one lock of the run, so two
# steps that run at once can not both pass the check. The lock is a file
# beside the folder of the areas, so no name a step takes reaches it. The
# size is the size the files say they have (du -sb), not the blocks they
# take: a file system that compresses keeps a file of zeros in few blocks.

# Take the lock of the totals of the run, held until the step ends or
# calls rehearsal_unlock. A program the step leaves running must close it.
rehearsal_lock() {
    mkdir -p "${RUN_DIR:?}/rehearsal"
    exec 9>"${RUN_DIR:?}/rehearsal.lock"
    flock -w 60 9 || rehearsal_fail "another step of the run held the totals for 60 s"
}

# Let another step of the run check the totals.
rehearsal_unlock() {
    exec 9>&-
}

# Make the area of the step under the lock, unless the run has 32 areas
# already.
rehearsal_make_area() {
    rehearsal_lock
    if [ ! -d "${AREA_DIR:?}" ]; then
        AREAS=0
        for AREA_FOUND in "${RUN_DIR:?}/rehearsal"/*; do
            if [ -d "${AREA_FOUND}" ]; then
                AREAS=$(( AREAS + 1 ))
            fi
        done
        if [ "${AREAS}" -ge 32 ]; then
            rehearsal_fail "a run has at most 32 areas"
        fi
    fi
    mkdir -p "${AREA_DIR:?}"
}

# Fail unless the run has room for $1 more bytes and $2 more files or
# folders, counted at any depth of its areas. Call it under the lock, and
# write before rehearsal_unlock.
rehearsal_room() {
    BYTES_HELD=$(du -sb "${RUN_DIR:?}/rehearsal")
    BYTES_HELD="${BYTES_HELD%%[!0-9]*}"
    FILES_HELD=$(find "${RUN_DIR:?}/rehearsal" -mindepth 2 | wc -l)
    if [ $(( BYTES_HELD + $1 )) -gt $(( 1024 * 1048576 )) ]; then
        rehearsal_fail "the files of a run hold at most 1024 MiB in all"
    fi
    if [ $(( FILES_HELD + $2 )) -gt 1000 ]; then
        rehearsal_fail "the areas of a run hold at most 1000 files and folders"
    fi
}

# Set BYTES_OF to the bytes of the file $1, or 0 when it is no file.
rehearsal_bytes_of() {
    BYTES_OF=0
    if [ -f "$1" ]; then
        BYTES_OF=$(wc -c < "$1")
    fi
}
