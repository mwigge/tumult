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
# A small system may have no flock, and no du -b as busybox: a folder stands
# in for the lock there, and the sizes are added up file by file.

# Wait a little for the step that has the lock. After 60 s give up.
rehearsal_wait() {
    TRIES=$(( TRIES + 1 ))
    if [ "${TRIES}" -gt 600 ]; then
        rehearsal_fail "another step of the run held the totals for 60 s"
    fi
    sleep 0.1
}

# Take the lock of the totals of the run, held until the step ends or
# calls rehearsal_unlock. A program the step leaves running must close it.
rehearsal_lock() {
    mkdir -p "${RUN_DIR:?}/rehearsal"
    TRIES=0
    if command -v flock >/dev/null 2>&1; then
        exec 9>"${RUN_DIR:?}/rehearsal.lock"
        # The flock of busybox has no -w, so the wait is a loop.
        until flock -n 9; do
            rehearsal_wait
        done
        return 0
    fi
    # Only one step can make the folder. The trap removes it when the step
    # ends before it calls rehearsal_unlock.
    until mkdir "${RUN_DIR:?}/rehearsal.held" 2>/dev/null; do
        rehearsal_wait
    done
    trap 'rmdir "${RUN_DIR:?}/rehearsal.held"' EXIT
    trap 'exit 143' HUP INT TERM
}

# Let another step of the run check the totals.
rehearsal_unlock() {
    if command -v flock >/dev/null 2>&1; then
        exec 9>&-
        return 0
    fi
    rmdir "${RUN_DIR:?}/rehearsal.held"
    trap ':' EXIT
}

# Print the bytes the files of the run say they have.
rehearsal_bytes_held() {
    if BYTES_FOUND=$(du -sb "${RUN_DIR:?}/rehearsal" 2>/dev/null); then
        echo "${BYTES_FOUND%%[!0-9]*}"
        return 0
    fi
    find "${RUN_DIR:?}/rehearsal" -type f | {
        BYTES_FOUND=0
        while IFS= read -r FILE_FOUND; do
            # A file can go between the list and its count.
            BYTES_OF_FILE=$(wc -c < "${FILE_FOUND}" 2>/dev/null) || BYTES_OF_FILE=0
            BYTES_FOUND=$(( BYTES_FOUND + BYTES_OF_FILE ))
        done
        echo "${BYTES_FOUND}"
    }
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
    BYTES_HELD=$(rehearsal_bytes_held)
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
