import { describe, expect, it } from 'vitest';

import { actsOn, lookRows, notSaid } from './run-looks';
import type { LayerGap, RunLooks } from './types';

// What the page of a run says of where its test looked from, in words.

const SIGNALS = { target: 'orders', environment: 'staging', spans: 0, logs: 0, metrics: 0 };
const looks = (over: Partial<RunLooks>): RunLooks => ({
    checks: [],
    load: false,
    signals: SIGNALS,
    gaps: [],
    acts_on: [],
    ...over,
});
/** The rows as `place | sign word | text`. */
const said = (over: Partial<RunLooks>, journal = true) =>
    lookRows(looks(over), journal).map(
        ({ place, look, what }) => `${place} | ${look.sign} ${look.word} | ${what}`,
    );

describe('what a run looked at', () => {
    it('GIVEN a check, signals and no traces WHEN told THEN each has its own state', () => {
        expect(
            said({
                checks: [
                    { step: 'checkout answers', layer: 'black' },
                    { step: 'wait', layer: 'none' },
                ],
                load: true,
                signals: { ...SIGNALS, metrics: 1204, logs: 1 },
            }),
        ).toEqual([
            'Outside | ✓ checked | checkout answers · load test',
            'Told | ● recorded | 1,204 metric points and 1 log line, no check read them',
            'Inside | – none | no traces of "orders" in staging in the time of the run',
        ]);
    });

    it('GIVEN a check and signals of one place WHEN told THEN both are named, and whose word it is', () => {
        const [, told, inside] = said({
            checks: [
                { step: 'healthy', layer: 'grey' },
                { step: 'my query', layer: 'white', by: 'step' },
            ],
            signals: { ...SIGNALS, logs: 2, spans: 1 },
        });
        expect(told).toBe('Told | ✓ checked | healthy. Also recorded: 2 log lines');
        expect(inside).toBe(
            'Inside | ✓ checked | my query (as the test says). Also recorded: 1 span',
        );
    });

    it('GIVEN no check and no target WHEN told THEN it says why there is nothing', () => {
        expect(said({ signals: null })).toEqual([
            'Outside | – none | no check used the service as a user does',
            'Told | – none | the test names no target, so Tumult can not find its signals',
            'Inside | – none | the test names no target, so Tumult can not find its signals',
        ]);
        expect(said({ signals: { ...SIGNALS, environment: null } })[1]).toBe(
            'Told | – none | no metrics or logs of "orders" in the time of the run',
        );
    });

    it('GIVEN a check that does not say it WHEN told THEN an empty place is not called none', () => {
        const over: Partial<RunLooks> = {
            checks: [{ step: 'run my script' }, { step: 'page', layer: 'black' }],
        };
        expect(said(over).map((line) => line.split(' | ')[1])).toEqual([
            '✓ checked',
            '? not said',
            '? not said',
        ]);
        expect(notSaid(looks(over))).toEqual(['run my script']);
    });

    it('GIVEN an older run WHEN told THEN it is not recorded, and its signals and load still show', () => {
        expect(said({ checks: null, load: true, signals: { ...SIGNALS, spans: 7 } })).toEqual([
            'Outside | ✓ checked | load test',
            'Told | ? not recorded | this run is older than 3.2.0',
            'Inside | ● recorded | 7 spans, no check read them',
        ]);
        expect(said({ checks: null }, false)[0]).toBe(
            'Outside | ? not recorded | the lake has no journal of this run',
        );
        expect(notSaid(looks({ checks: null }))).toEqual([]);
    });
});

describe('a place with a gap of the target', () => {
    const gap = (rule: LayerGap['rule']): LayerGap => ({
        rule,
        text: 't',
        what_to_do: 'w',
        guide: 'g',
    });
    const OUTSIDE = gap('never_from_outside');
    const WHY = gap('nothing_says_why');
    const signs = (over: Partial<RunLooks>) => said(over).map((line) => line.split(' | ')[1]);

    it('GIVEN a gap WHEN told THEN the row has the word of the table on Resilience, and why', () => {
        expect(said({ gaps: [OUTSIDE] })[0]).toBe(
            'Outside | × gap | no check used the service as a user does',
        );
        expect(signs({ gaps: [WHY] })).toEqual(['– none', '× gap', '– none']);
        expect(signs({ gaps: [OUTSIDE, WHY] })).toEqual(['× gap', '× gap', '– none']);
    });

    it('GIVEN an older run or a silent check WHEN the target has a gap THEN the row says gap too', () => {
        expect(signs({ checks: null, gaps: [OUTSIDE] })[0]).toBe('× gap');
        expect(signs({ checks: [{ step: 'my script' }], gaps: [OUTSIDE] })[0]).toBe('× gap');
    });

    it('GIVEN a run that did look there WHEN told THEN what it saw wins', () => {
        const seen = {
            checks: [{ step: 'page', layer: 'black' as const }],
            signals: { ...SIGNALS, logs: 1 },
        };
        expect(signs({ ...seen, gaps: [OUTSIDE, WHY] })).toEqual([
            '✓ checked',
            '● recorded',
            '– none',
        ]);
    });
});

describe('what a run acted on', () => {
    it('GIVEN faults WHEN told THEN each place is named once with its faults', () => {
        const fault = (place: string | null, name: string | null, step = 'a step') => ({
            step,
            function: name,
            place,
        });
        expect(
            actsOn([
                fault('container', 'pause-container'),
                fault('network', 'add-latency'),
                fault('container', 'kill-container'),
                fault('container', 'kill-container'),
                fault(null, null, 'my script'),
            ]),
        ).toBe(
            'container (pause-container, kill-container) · network (add-latency) · not known (my script)',
        );
        expect(actsOn([])).toBe('');
    });
});
