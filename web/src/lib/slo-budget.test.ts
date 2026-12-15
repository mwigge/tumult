import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import {
    burnedText,
    fmtSeconds,
    RTS_LIMBS,
    rtsFacts,
    rtsLimbRows,
    rtsVerdict,
    showsBand,
    sloRows,
} from './slo-budget';
import type { EvidenceObjective, EvidenceSlo, RtsReading } from './types';

/** A verdict on the objective `id`, which names the SLO `slo`. */
function objective(id: string, slo: string | null): EvidenceObjective {
    return {
        nfr_id: id,
        kind: 'error_rate',
        metric: `probe.${id}.error_rate`,
        operator: 'lte',
        threshold: 0.001,
        observed: 0.8,
        state: 'breached',
        margin: -0.799,
        criticality: 'major',
        recovered: null,
        reason: null,
        slo_id: slo,
    };
}

/** The reading of the run whose orders were down for almost two hours. */
const TWO_HOURS: RtsReading = {
    critical_service: true,
    time_to_detect_s: 51.84,
    detected_by: 'page',
    time_to_act_s: 900,
    time_to_recover_s: 6600,
    projected_downtime_s: 7551.84,
    limbs: [
        {
            limb: 'rts1772.art9.3.a',
            over_s: 86400,
            applies: true,
            time_left_to_act_s: 79748.16,
            met: false,
        },
        {
            limb: 'rts1772.art9.3.b',
            over_s: 7200,
            applies: true,
            time_left_to_act_s: 548.16,
            met: true,
        },
    ],
    criterion_met: true,
};

const ORDERS: EvidenceSlo = {
    slo_id: 'orders-availability',
    bad_events: 11,
    budget_burned: 2.357922,
    downtime_seen_s: 6600,
    projected_downtime_s: 7551.84,
    rts: TWO_HOURS,
};

describe('fmtSeconds', () => {
    it('writes a time in the units the report writes it', () => {
        const written = [0.25, 51.84, 900, 548.16, 6600, 7551.84, 79748.16].map(fmtSeconds);
        expect(written).toEqual([
            '250 ms',
            '51.8 s',
            '15 min 0 s',
            '9 min 8 s',
            '1 h 50 min',
            '2 h 6 min',
            '22 h 9 min',
        ]);
    });
});

describe('burnedText', () => {
    it('writes the share of the budget a run burned, and says when it had no event', () => {
        expect([0, 0.0125, 2.357922].map(burnedText)).toEqual(['0.00 %', '1.25 %', '235.79 %']);
        expect(burnedText(null)).toBe('no events');
    });
});

describe('sloRows', () => {
    it('says what the run cost each SLO, with the objectives that name it', () => {
        const quiet: EvidenceSlo = {
            slo_id: 'search-latency',
            bad_events: 0,
            budget_burned: 0,
            downtime_seen_s: 0,
            projected_downtime_s: null,
            rts: null,
        };
        const rows = sloRows({
            slos: [ORDERS, quiet],
            objectives: [
                objective('orders-up', 'orders-availability'),
                objective('rto', null),
                objective('orders-fast', 'orders-availability'),
            ],
        });
        expect(rows).toEqual([
            {
                slo: 'orders-availability',
                objectives: 'orders-up, orders-fast',
                bad: '11',
                budget: '235.79 %',
                downtime: '1 h 50 min',
                band: null,
            },
            {
                slo: 'search-latency',
                objectives: '—',
                bad: '0',
                budget: '0.00 %',
                downtime: 'none',
                band: null,
            },
        ]);
    });

    it('gives the band of test advice each SLO had at the start of the run', () => {
        const rows = sloRows({
            slos: [
                { ...ORDERS, band_at_start: 'protect' },
                { ...ORDERS, slo_id: 'search-latency', band_at_start: null },
            ],
            objectives: [],
        });
        expect(rows.map((row) => row.band)).toEqual(['protect', null]);
        expect(showsBand(rows)).toBe(true);
    });

    it('shows no band at start for a journal that kept none', () => {
        const kept = sloRows({
            slos: [ORDERS, { ...ORDERS, band_at_start: null }],
            objectives: [],
        });
        expect(showsBand(kept)).toBe(false);
        expect(showsBand([])).toBe(false);
    });

    it('says that a run without an event of the SLO has no budget to tell', () => {
        const none: EvidenceSlo = {
            ...ORDERS,
            bad_events: 0,
            budget_burned: null,
            downtime_seen_s: null,
            rts: null,
        };
        const [row] = sloRows({ slos: [none], objectives: [] });
        expect([row.budget, row.downtime]).toEqual(['no events', 'no events']);
    });

    it('has no row for a run stored by a daemon before SLOs', () => {
        expect(sloRows({ objectives: [] })).toEqual([]);
    });
});

describe('rtsVerdict', () => {
    it('says the outage meets 1 of the 2 criteria a major incident needs, never that it is major', () => {
        const said = rtsVerdict(TWO_HOURS);
        expect(said).toBe(
            'Handled as fast as in this run, this outage would meet the duration and downtime ' +
                'criterion of Art. 9(3) of RTS 2024/1772: 1 of the 2 criteria Art. 8(1)(b) ' +
                'needs for a major incident. This is a reading aid, not a classification.',
        );
        expect(said).not.toMatch(/is a major incident/);
    });

    it('says when the outage would not meet the criterion', () => {
        expect(rtsVerdict({ ...TWO_HOURS, criterion_met: false })).toBe(
            'Handled as fast as in this run, this outage would not meet the duration and ' +
                'downtime criterion of Art. 9(3) of RTS 2024/1772.',
        );
    });

    it('says why the run cannot tell', () => {
        const undetected: RtsReading = {
            ...TWO_HOURS,
            time_to_detect_s: undefined,
            criterion_met: null,
        };
        expect(rtsVerdict(undetected)).toBe(
            'No alert of the SLO would fire at the error share of this outage, so the run ' +
                'cannot tell how long it would last.',
        );
        expect(rtsVerdict({ ...TWO_HOURS, critical_service: null, criterion_met: null })).toBe(
            'The run does not say whether the service supports critical or important ' +
                'functions: set target.criticality to read the downtime limb.',
        );
    });
});

describe('rtsFacts', () => {
    it('lists the times the reading adds up', () => {
        expect(rtsFacts(TWO_HOURS)).toEqual([
            ['Supports critical or important functions', 'yes'],
            ['Time to detect', '51.8 s, by the alert page'],
            ['Time to act', '15 min 0 s, as the reading takes it'],
            ['Time to recover', '1 h 50 min'],
            ['Projected downtime', '2 h 6 min'],
        ]);
    });

    it('says what the reading does not know', () => {
        const unknown: RtsReading = {
            ...TWO_HOURS,
            critical_service: null,
            time_to_detect_s: undefined,
            detected_by: undefined,
            projected_downtime_s: undefined,
        };
        const facts = new Map(rtsFacts(unknown));
        expect(facts.get('Supports critical or important functions')).toBe('not said');
        expect(facts.get('Time to detect')).toBe('no alert would fire');
        expect(facts.get('Projected downtime')).toBe('not known');
    });
});

describe('rtsLimbRows', () => {
    it('reads each limb with its limit, whether it holds, the time left to act and whether it is met', () => {
        expect(rtsLimbRows(TWO_HOURS)).toEqual([
            {
                limb: 'Art. 9(3)(a): the incident lasts longer than 24 hours.',
                limit: '24 h',
                holds: 'yes',
                left: '22 h 9 min',
                met: 'no',
            },
            {
                limb:
                    'Art. 9(3)(b): the service is down longer than 2 hours, for an ICT service ' +
                    'that supports critical or important functions.',
                limit: '2 h',
                holds: 'yes',
                left: '9 min 8 s',
                met: 'yes',
            },
        ]);
    });

    it('says none is left when the limit passes however fast the team acts, and not known without a detection', () => {
        const [late, undetected] = rtsLimbRows({
            ...TWO_HOURS,
            limbs: [
                { ...TWO_HOURS.limbs[1], time_left_to_act_s: -30 },
                { ...TWO_HOURS.limbs[1], time_left_to_act_s: undefined, applies: null, met: null },
            ],
        });
        expect(late.left).toBe('none');
        expect([undetected.left, undetected.holds, undetected.met]).toEqual([
            'not known',
            'not known',
            'not known',
        ]);
    });

    it('shows a limb this page does not know by its id', () => {
        const [row] = rtsLimbRows({
            ...TWO_HOURS,
            limbs: [{ ...TWO_HOURS.limbs[0], limb: 'rts1772.art9.4' }],
        });
        expect(row.limb).toBe('rts1772.art9.4');
    });
});

describe('RTS_LIMBS', () => {
    it('names each limb in the words of the preset of tumult-core', () => {
        const rust = readFileSync(
            new URL('../../../tumult-core/src/slo/rts.rs', import.meta.url),
            'utf8',
        );
        // Each limb of the table: its id, its paragraph and what it says,
        // a text that may go on over the next line after a backslash.
        const limb =
            /id: "([^"]+)",\s*paragraph: "([^"]+)",[\s\S]*?says: "((?:[^"\\]|\\[\s\S])*)"/g;
        const limbs = [...rust.matchAll(limb)].map(([, id, paragraph, says]) => {
            const words = says.replace(/\\\n\s*/g, '');
            return [id, `${paragraph}: ${words.charAt(0).toLowerCase()}${words.slice(1)}`];
        });
        expect(limbs.length).toBe(2);
        expect(Object.entries(RTS_LIMBS)).toEqual(limbs);
    });
});
