import { describe, expect, it } from 'vitest';

import { BAND } from './chart-theme';
import { gaugeLegend, gaugeOption } from './dora';
import { chartTokens } from './echarts';
import type { MaturityReport } from './types';

// The ring of the DORA gauge: what each part of it means is in words, on the
// ring and under it.

const at = (level: number, target: number) =>
    ({ level, target, index: 2.4, capped: false }) as MaturityReport;

interface Ring {
    axisLine: { lineStyle: { color: [number, string][] } };
    axisLabel: { formatter: (v: number) => string };
}
const ring = (m: MaturityReport): Ring =>
    (gaugeOption(m, 'tumult-dark') as { series: Ring[] }).series[0]!;
const words = (m: MaturityReport) => [1, 2, 3, 4, 5].map(ring(m).axisLabel.formatter);
const rest = chartTokens('tumult-dark').split;

describe('the ring of the DORA gauge', () => {
    it('GIVEN a level under the target WHEN drawn THEN both are named at their place', () => {
        expect(words(at(2, 3))).toEqual(['1', '2 level', '3 target', '4', '5']);
        expect(ring(at(2, 3)).axisLine.lineStyle.color).toEqual([
            [0.25, BAND.good],
            [0.5, BAND.fair],
            [1, rest],
        ]);
        expect(gaugeLegend(at(2, 3), 'tumult-dark')).toEqual([
            { label: 'reached: level 2', color: BAND.good },
            { label: 'missing, up to the target: level 3', color: BAND.fair },
            { label: 'above the target', color: rest },
        ]);
    });

    it('GIVEN the target is reached WHEN drawn THEN nothing is missing', () => {
        expect(words(at(3, 3))).toEqual(['1', '2', '3 level, target', '4', '5']);
        expect(gaugeLegend(at(3, 3), 'tumult-dark').map((item) => item.label)).toEqual([
            'reached: level 3, the target',
            'above the target',
        ]);
    });

    it('GIVEN a level over the target WHEN drawn THEN all of it is reached', () => {
        expect(ring(at(4, 2)).axisLine.lineStyle.color.map(([, color]) => color)).toEqual([
            BAND.good,
            BAND.good,
            rest,
        ]);
        expect(gaugeLegend(at(4, 2), 'tumult-dark').map((item) => item.label)).toEqual([
            'reached: level 4, over the target 2',
            'above the level',
        ]);
    });

    it('GIVEN the highest level WHEN drawn THEN there is nothing above it', () => {
        expect(gaugeLegend(at(5, 3), 'tumult-dark').map((item) => item.label)).toEqual([
            'reached: level 5, over the target 3',
        ]);
    });
});
