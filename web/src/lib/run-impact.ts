// What the Impact panel says of a run, in words and in the units of what was
// measured. A number that is not known says so, with the reason.

import { BAND } from './chart-theme';
import type { StateLook } from './state-look';
import type { PlannedOutage, ProbeValues, RunImpact } from './types';

const IN_TIME: StateLook = { word: 'back in time', sign: '✓', color: BAND.good, filled: true };
const NOT_BACK: StateLook = { word: 'not seen back', sign: '×', color: BAND.poor, filled: true };

/** Whether the guard saw its target back. */
export const guardLook = (outage: PlannedOutage): StateLook =>
    outage.back_after_s == null ? NOT_BACK : IN_TIME;

/** How long the target took, of how long it had, both from the start of the fault. */
export function guardText({ allowed_s, back_after_s }: PlannedOutage): string {
    if (back_after_s == null) return `in the ${allowed_s} s it had`;
    return `after ${back_after_s.toFixed(1)} s, of ${allowed_s} s allowed`;
}

/** What the checks of the run saw. */
const SEEN: Partial<Record<RunImpact['recovery_status'], string>> = {
    no_outage: 'No check failed while the run watched.',
    unrecovered: 'The checks did not pass again while the run watched.',
    undetermined: 'How long the target was down is not known: a step of the run failed.',
};

/** The same of a run that did not store it: read from its usual range. */
const COMPARED: Partial<Record<RunImpact['recovery_status'], string>> = {
    unrecovered: 'Not all readings were back in their usual range while the run watched.',
    undetermined: 'Whether it recovered is not known: there are too few readings after the fault.',
    not_measurable: 'Whether it recovered is not known: no check could be compared.',
};

/** Whether the target recovered, in one sentence. */
export function recoveryText(run: RunImpact): string {
    const { recovery_status: status, recovery_time_s: time } = run;
    const checks = run.recovery_from === 'checks';
    if (time !== null) {
        const seconds = `${time.toFixed(1)} s`;
        return checks
            ? `The checks failed for ${seconds}, and then passed again.`
            : `Its readings were back in their usual range ${seconds} after the fault.`;
    }
    return (checks ? SEEN : COMPARED)[status] ?? 'Whether it recovered is not known.';
}

const NOT_MEASURED = 'not measured';

/** `value` with its unit. A share is shown in percent. */
export function valueText(value: number | null, unit: string): string {
    if (value === null) return NOT_MEASURED;
    const [shown, sign] = unit === 'share' ? [value * 100, '%'] : [value, unit];
    return `${shown.toLocaleString('en', { maximumFractionDigits: 1 })} ${sign}`;
}

/** The units of what a fault makes fall: the worst value of it is the lowest. */
const FALLS = new Set(['requests/s', 'requests']);

/** The value furthest on the bad side since the fault began. */
export const worstText = ({ unit, highest, lowest }: ProbeValues): string =>
    FALLS.has(unit) ? `lowest ${valueText(lowest, unit)}` : valueText(highest, unit);
