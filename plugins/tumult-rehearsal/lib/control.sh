#!/bin/sh
# The event a script acts at, when it runs as a control. Source it after
# validate.sh.

# Whether the step acts now. A method step always acts. A control runs at
# each event of the run, so it acts only at the event TUMULT_AT names:
# before_experiment, after_experiment or both.
rehearsal_acts_now() {
    EVENT="${TUMULT_CONTROL_EVENT:-}"
    AT="${TUMULT_AT:-before_experiment}"
    validate_enum "TUMULT_AT" "${AT}" "before_experiment after_experiment both"
    if [ -z "${EVENT}" ] || [ "${AT}" = "${EVENT}" ]; then
        return 0
    fi
    if [ "${AT}" = "both" ]; then
        case "${EVENT}" in
            before_experiment|after_experiment) return 0 ;;
        esac
    fi
    return 1
}
