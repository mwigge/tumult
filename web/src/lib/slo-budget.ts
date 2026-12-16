// What a run cost the SLOs its objectives name, and how its outage reads
// against the RTS 2024/1772 preset: the words and numbers of the panel of
// the page of a run. The words are the ones of the report `tumult report`
// writes (`tumult-cli/src/commands/report/html/slos.rs`).

import type { RtsLimbReading, RtsReading, RunEvidence, TestBand } from './types';

const DASH = '—';
const NO_EVENTS = 'no events';
const NOT_KNOWN = 'not known';

/**
 * A time of `s` seconds in the units the report writes it: ms under a
 * second, s under a minute, min and s under an hour, then h and min.
 */
export function fmtSeconds(s: number): string {
    if (s < 1) return `${Math.round(s * 1000)} ms`;
    if (s < 60) return `${s.toFixed(1)} s`;
    if (s < 3600) {
        const whole = Math.round(s);
        const minutes = Math.floor(whole / 60);
        return `${minutes} min ${whole - minutes * 60} s`;
    }
    const minutes = Math.round(s / 60);
    const hours = Math.floor(minutes / 60);
    return `${hours} h ${minutes - hours * 60} min`;
}

/** What the run cost one SLO, as the panel shows it. */
export interface SloRow {
    slo: string;
    /** The objectives of the run that name the SLO. */
    objectives: string;
    bad: string;
    budget: string;
    downtime: string;
    /** The band of the test advice of the SLO when the run started; `null` when the run kept none. */
    band: TestBand | null;
}

/** The share of the error budget of one window a run burned, as a percent with two decimals. */
export function burnedText(share: number | null): string {
    return share === null ? NO_EVENTS : `${(share * 100).toFixed(2)} %`;
}

function downtime(seen: number | null): string {
    if (seen === null) return NO_EVENTS;
    return seen === 0 ? 'none' : fmtSeconds(seen);
}

/** What the run cost each SLO: one row for each, with the objectives that name it. */
export function sloRows(evidence: Pick<RunEvidence, 'slos' | 'objectives'>): SloRow[] {
    return (evidence.slos ?? []).map((slo) => {
        const naming = evidence.objectives
            .filter((objective) => objective.slo_id === slo.slo_id)
            .map((objective) => objective.nfr_id);
        return {
            slo: slo.slo_id,
            objectives: naming.length > 0 ? naming.join(', ') : DASH,
            bad: slo.bad_events === null ? DASH : String(slo.bad_events),
            budget: burnedText(slo.budget_burned),
            downtime: downtime(slo.downtime_seen_s),
            band: slo.band_at_start ?? null,
        };
    });
}

/**
 * Whether the panel shows the band at start: when the run kept one for an
 * SLO. A journal that kept none shows the panel as before.
 */
export function showsBand(rows: readonly Pick<SloRow, 'band'>[]): boolean {
    return rows.some((row) => row.band !== null);
}

/**
 * Each limb of the preset in the words of the report: the paragraph and
 * what it says. The ids and the words are the ones of `RTS_2024_1772` in
 * `tumult-core/src/slo/rts.rs`, and `slo-budget.test.ts` fails when the two
 * differ.
 */
export const RTS_LIMBS: Readonly<Record<string, string>> = {
    'rts1772.art9.3.a': 'Art. 9(3)(a): the incident lasts longer than 24 hours.',
    'rts1772.art9.3.b':
        'Art. 9(3)(b): the service is down longer than 2 hours, for an ICT service that ' +
        'supports critical or important functions.',
};

/** What the reading says of the criterion, in one sentence. It never says an outage is major. */
export function rtsVerdict(reading: RtsReading): string {
    if (reading.criterion_met === true) {
        return (
            'Handled as fast as in this run, this outage would meet the duration and downtime ' +
            'criterion of Art. 9(3) of RTS 2024/1772: 1 of the 2 criteria Art. 8(1)(b) needs ' +
            'for a major incident. This is a reading aid, not a classification.'
        );
    }
    if (reading.criterion_met === false) {
        return (
            'Handled as fast as in this run, this outage would not meet the duration and ' +
            'downtime criterion of Art. 9(3) of RTS 2024/1772.'
        );
    }
    if (reading.time_to_detect_s === undefined) {
        return (
            'No alert of the SLO would fire at the error share of this outage, so the run ' +
            'cannot tell how long it would last.'
        );
    }
    return (
        'The run does not say whether the service supports critical or important functions: ' +
        'set target.criticality to read the downtime limb.'
    );
}

function yesNo(value: boolean | null, unknown = NOT_KNOWN): string {
    if (value === null) return unknown;
    return value ? 'yes' : 'no';
}

/** The times the reading adds up, each with its name. */
export function rtsFacts(reading: RtsReading): [string, string][] {
    const detect =
        reading.time_to_detect_s === undefined
            ? 'no alert would fire'
            : `${fmtSeconds(reading.time_to_detect_s)}, by the alert ${reading.detected_by ?? DASH}`;
    return [
        ['Supports critical or important functions', yesNo(reading.critical_service, 'not said')],
        ['Time to detect', detect],
        ['Time to act', `${fmtSeconds(reading.time_to_act_s)}, as the reading takes it`],
        ['Time to recover', fmtSeconds(reading.time_to_recover_s)],
        [
            'Projected downtime',
            reading.projected_downtime_s === undefined
                ? NOT_KNOWN
                : fmtSeconds(reading.projected_downtime_s),
        ],
    ];
}

/** One limb of the reading, as the panel shows it. */
export interface RtsLimbRow {
    limb: string;
    limit: string;
    holds: string;
    left: string;
    met: string;
}

function timeLeft(limb: RtsLimbReading): string {
    if (limb.time_left_to_act_s === undefined) return NOT_KNOWN;
    return limb.time_left_to_act_s > 0 ? fmtSeconds(limb.time_left_to_act_s) : 'none';
}

/** Each limb of the reading: its words, its limit, whether it holds, the time left to act and whether it is met. */
export function rtsLimbRows(reading: RtsReading): RtsLimbRow[] {
    return reading.limbs.map((limb) => ({
        limb: RTS_LIMBS[limb.limb] ?? limb.limb,
        limit: `${limb.over_s / 3600} h`,
        holds: yesNo(limb.applies),
        left: timeLeft(limb),
        met: yesNo(limb.met),
    }));
}
