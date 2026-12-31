import { describe, expect, it } from 'vitest';

import { BAND } from '#lib/chart-theme.js';
import { chartTokens } from '#lib/echarts.js';
import {
    groupedOverlay,
    outcomeBarLegend,
    outcomeBars,
    outcomeColor,
    outcomeLegend,
    outcomeLineLegend,
} from './overlays';
import type { DayRuns, ExperimentWindow } from './types';

const DARK = chartTokens('tumult-dark');
const LIGHT = chartTokens('tumult-light');

interface Marker {
    xAxis: number | string;
    name: string;
    runId: string | null;
    lineStyle: { color: string; type?: string };
    label?: { show?: boolean; align?: string };
}
describe('outcomeLegend', () => {
    it('names each band colour with the statuses it stands for', () => {
        expect(outcomeLegend(DARK)).toEqual([
            { label: 'completed', color: BAND.good },
            { label: 'deviated, failed, halted', color: BAND.poor },
            { label: 'aborted, interrupted, not ended', color: DARK.text },
        ]);
    });

    it('names the band colours in the tokens of the light theme', () => {
        expect(outcomeLegend(LIGHT).map((item) => item.color)).toEqual([
            BAND.good,
            BAND.poor,
            LIGHT.text,
        ]);
    });

    it('gives each status the colour its band is drawn in', () => {
        for (const item of outcomeLegend(DARK)) {
            for (const status of item.label.split(', ')) {
                expect(outcomeColor(status === 'not ended' ? null : status, DARK)).toBe(item.color);
            }
        }
    });
});

describe('outcomeBars', () => {
    const DAY_S = 86_400;
    const days: DayRuns[] = [
        { ts: 0, v: 4, pass: 2, fail: 1, no_evidence: 1 },
        { ts: DAY_S, v: 3, pass: 0, fail: 3, no_evidence: 0 },
    ];

    it('GIVEN the runs of two days WHEN stacked THEN each part counts its runs of each day', () => {
        const parts = outcomeBars(days, DARK) as { stack: string; data: number[] }[];
        expect(parts.map(({ stack, data }) => ({ stack, data }))).toEqual([
            { stack: 'runs', data: [2, 0] },
            { stack: 'runs', data: [1, 3] },
            { stack: 'runs', data: [1, 0] },
        ]);
    });

    it('GIVEN either theme WHEN stacked THEN each part has the colour and the words of its legend item', () => {
        for (const tokens of [DARK, LIGHT]) {
            const parts = outcomeBars(days, tokens) as {
                name: string;
                itemStyle: { color: string };
            }[];
            expect(
                parts.map((part) => ({ label: part.name, color: part.itemStyle.color })),
            ).toEqual(outcomeLegend(tokens));
        }
    });

    it('GIVEN a failed run WHEN stacked THEN its part has stripes in the bar and in the legend', () => {
        const parts = outcomeBars(days, DARK) as { itemStyle: { decal?: object } }[];
        expect(parts.map((part) => part.itemStyle.decal !== undefined)).toEqual([
            false,
            true,
            false,
        ]);
        expect(outcomeBarLegend(DARK).map((item) => item.mark)).toEqual([
            undefined,
            'stripes',
            undefined,
        ]);
    });
});

describe('the legend of the lines', () => {
    it('GIVEN the legend WHEN shown THEN it has the line of each way and its words', () => {
        expect(outcomeLineLegend(DARK)).toEqual([
            { label: 'completed', color: BAND.good, mark: 'line' },
            { label: 'deviated, failed, halted', color: BAND.poor, mark: 'dashed' },
            { label: 'aborted, interrupted, not ended', color: DARK.text, mark: 'dotted' },
        ]);
    });
});

// Nineteen runs in four minutes were a wall of lines over the band.
describe('groupedOverlay', () => {
    const MINUTE = 60_000;
    const at = (id: string, minute: number, outcome = 'completed'): ExperimentWindow => ({
        id,
        name: `the test ${id}`,
        start_ns: minute * MINUTE * 1e6,
        end_ns: (minute * MINUTE + 5_000) * 1e6,
        outcome,
    });
    // 600 px for an hour: eight minutes are the 80 px of one group.
    const axis = { min: 0, max: 60 * MINUTE };
    interface Mark extends Omit<Marker, 'label'> {
        label: { show: boolean; align?: string; distance?: number };
        lineStyle: { color: string; type: string; width: number };
    }
    const marksOf = (runs: ExperimentWindow[], named?: string) => {
        const series = groupedOverlay(runs, DARK, axis, 600, named) as unknown as {
            z: number;
            markLine: { z: number; data: Mark[] };
            markArea: { z: number; data: { runId?: string }[][] };
        };
        return series;
    };

    it('counts the runs that are close together, and draws one line for them', () => {
        const runs = [at('a', 40), at('b', 41, 'failed'), at('c', 47), at('d', 49)];
        const { data } = marksOf(runs).markLine;
        expect(
            data.map((mark) => [Number(mark.xAxis) / MINUTE, mark.name, mark.label.show]),
        ).toEqual([
            [40, '3 tests', true],
            [49, 'the test d — completed', false],
        ]);
        expect(data.map((mark) => mark.runId)).toEqual([null, 'd']);
    });

    it('says without a colour how a run ended, in the tokens of the theme', () => {
        const runs = ['completed', 'failed', 'aborted'].map((o, i) => at(o, i * 20, o));
        const { data } = marksOf([...runs, { ...at('now', 55), outcome: null }]).markLine;
        expect(data.map((mark) => mark.lineStyle.type)).toEqual([
            'solid',
            'dashed',
            'dotted',
            'dotted',
        ]);
        const light = groupedOverlay([at('a', 1), at('b', 2)], LIGHT, axis, 600);
        const { markLine } = light as unknown as { markLine: { data: Mark[] } };
        expect(markLine.data[0]?.lineStyle.color).toBe(`${LIGHT.text}99`);
    });

    it('names the run that the page speaks of, on a line of its own over the counts', () => {
        const runs = [at('a', 40), at('lock', 41, 'halted'), at('c', 42)];
        const { markLine, markArea } = marksOf(runs, 'lock');
        const [group, lock] = markLine.data;
        expect(group?.name).toBe('2 tests');
        expect(lock).toMatchObject({ runId: 'lock', name: 'the test lock' });
        expect(lock?.label.show).toBe(true);
        expect(lock?.label.distance).toBeGreaterThan(16);
        expect(lock?.lineStyle.width).toBeGreaterThan(group?.lineStyle.width ?? 9);
        // Only its time is shaded.
        expect(markArea.data.map(([from]) => from?.runId)).toEqual(['lock']);
    });

    it('is under the line and the band', () => {
        const { z, markLine, markArea } = marksOf([at('a', 1)], 'a');
        expect([z, markLine.z, markArea.z].every((layer) => layer < 2)).toBe(true);
    });

    it('leaves out the runs that began before or after the axis', () => {
        expect(groupedOverlay([at('a', -1), at('b', 61)], DARK, axis, 600)).toBeNull();
    });

    it('keeps a name at the end of the axis inside the chart', () => {
        expect(marksOf([at('a', 59)], 'a').markLine.data[0]?.label.align).toBe('right');
        expect(marksOf([at('a', 1)], 'a').markLine.data[0]?.label.align).toBe('left');
    });
});
