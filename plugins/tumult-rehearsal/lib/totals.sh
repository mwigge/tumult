#!/bin/sh
# The totals of one run, which hold on every seat: at most 32 areas, 4
# workers, 1024 MiB of fills and 1000 files in its areas. Source it after
# rehearsal.sh, in a script that writes.

# Make the area of the step, unless the run has 32 areas already.
rehearsal_make_area() {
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

# Set FILES_HELD to the number of files in the areas of the run.
rehearsal_files_held() {
    FILES_HELD=0
    for FILE_FOUND in "${RUN_DIR:?}/rehearsal"/*/*; do
        if [ -f "${FILE_FOUND}" ]; then
            FILES_HELD=$(( FILES_HELD + 1 ))
        fi
    done
}
