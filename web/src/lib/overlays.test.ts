import { describe, expect, it } from 'vitest';

import { BAND } from '#lib/chart-theme.js';
import { chartTokens } from '#lib/echarts.js';
import {
    experimentOverlay,
    groupedOverlay,
    labelGap,
    outcomeBarLegend,
    outcomeBars,
    outcomeColor,
    outcomeLegend,
    outcomeLineLegend,
    spacedLabels,
} from './overlays';
import type { DayRuns, ExperimentWindow } from './types';

const DARK = chartTokens('tumult-dark');
const LIGHT = chartTokens('tumult-light');

const HOUR_MS = 3_600_000;
const DAY = '2026-11-15';
const toDay = (): string => DAY;

function run(i: number, outcome: string | null = 'completed'): ExperimentWindow {
    const start = Date.UTC(2026, 10, 15, i) * 1e6;
    return {
        id: `run-${i}`,
        name: `exp-${i}`,
        start_ns: start,
        end_ns: start + HOUR_MS * 1e6,
        outcome,
    };
}

interface Marker {
    xAxis: number | string;
    name: string;
    runId: string | null;
    lineStyle: { color: string; type?: string };
    label?: { show?: boolean; align?: string };
}
interface Overlay {
    markLine: { label: { position: string; color: string }; data: Marker[] };
    markArea: { data: { itemStyle?: { color: string } }[][] };
}

function overlayOf(
    runs: ExperimentWindow[],
    toX?: (ms: number) => number | string,
    gap?: number,
    axis?: { min: number; max: number },
    tokens = DARK,
): Overlay {
    const series = experimentOverlay(runs, tokens, toX, gap, axis);
    if (series === null) throw new Error('no overlay');
    return series as unknown as Overlay;
}

describe('experimentOverlay', () => {
    it('GIVEN no runs WHEN building THEN there is no overlay', () => {
        expect(experimentOverlay([], DARK)).toBeNull();
    });

    it('GIVEN runs at different times WHEN building THEN each run has its own named marker', () => {
        const markers = overlayOf([run(1), run(2, 'failed')]).markLine.data;
        expect(markers.map((m) => m.name)).toEqual(['exp-1 — completed', 'exp-2 — failed']);
        expect(markers.map((m) => m.runId)).toEqual(['run-1', 'run-2']);
        expect(markers[1]?.lineStyle.color).toBe(BAND.poor);
    });

    it('GIVEN many runs on one day column WHEN building THEN one marker counts them', () => {
        const runs = [run(1), run(2), run(3, 'deviated')];
        const markers = overlayOf(runs, toDay).markLine.data;
        expect(markers).toHaveLength(1);
        expect(markers[0]).toMatchObject({ xAxis: DAY, name: '3 runs', runId: null });
        expect(markers[0]?.lineStyle.color).toBe(DARK.text);
    });

    it('GIVEN runs on one column with one outcome WHEN building THEN the marker keeps its colour', () => {
        const markers = overlayOf([run(1, 'failed'), run(2, 'failed')], toDay).markLine.data;
        expect(markers[0]?.lineStyle.color).toBe(outcomeColor('failed', DARK));
    });

    it('GIVEN any overlay WHEN labelled THEN the label stays upright above the line', () => {
        // A label inside a vertical line turns with it: stacked runs drew
        // their names on top of each other, sideways, across the bar.
        expect(overlayOf([run(1)], toDay).markLine.label.position).toBe('end');
    });

    it('GIVEN runs on one column WHEN building THEN every run keeps its band', () => {
        expect(overlayOf([run(1), run(2)], toDay).markArea.data).toHaveLength(2);
    });

    it('GIVEN the light tokens WHEN building THEN bands, lines and labels are drawn in them', () => {
        const overlay = overlayOf([run(1), run(2, 'failed')], undefined, 0, undefined, LIGHT);
        expect(overlay.markArea.data.map(([from]) => from?.itemStyle?.color)).toEqual([
            `${BAND.good}1a`,
            `${BAND.poor}1a`,
        ]);
        expect(overlay.markLine.data.map((m) => m.lineStyle.color)).toEqual([BAND.good, BAND.poor]);
        expect(overlay.markLine.label.color).toBe(LIGHT.text);
    });
});

describe('spacedLabels', () => {
    it('GIVEN close x values WHEN spaced THEN only labels a full gap apart are shown', () => {
        expect(spacedLabels([0, 5, 50, 52, 200], 40)).toEqual([true, false, true, false, true]);
    });

    it('GIVEN unsorted x values WHEN spaced THEN each flag stays with its own value', () => {
        expect(spacedLabels([200, 52, 0, 50, 5], 40)).toEqual([true, false, true, true, false]);
    });

    it('GIVEN no gap WHEN spaced THEN every label is shown', () => {
        expect(spacedLabels([1, 1, 2], 0)).toEqual([true, true, true]);
    });
});

describe('labelGap', () => {
    it('GIVEN a time axis WHEN measured THEN the gap is a share of the visible span', () => {
        expect(labelGap({ min: 1000, max: 11_000 }, 1600)).toBe(1000);
    });

    it('GIVEN a narrow chart WHEN measured THEN a name takes more of it', () => {
        expect(labelGap({ min: 0, max: 10_000 }, 320)).toBe(5000);
    });

    it('GIVEN a chart narrower than a name, or not measured yet WHEN measured THEN there is room for one', () => {
        expect(labelGap({ min: 0, max: 10_000 }, 100)).toBe(10_000);
        expect(labelGap({ min: 0, max: 10_000 }, -76)).toBe(10_000);
    });
});

describe('experimentOverlay label spacing', () => {
    const MINUTE_NS = 60e9;
    const close: ExperimentWindow = {
        ...run(1),
        id: 'run-1b',
        start_ns: run(1).start_ns + MINUTE_NS,
    };

    it('GIVEN two runs a minute apart WHEN labels need an hour THEN the second label is hidden', () => {
        const markers = overlayOf([run(1), close], undefined, HOUR_MS).markLine.data;
        expect(markers).toHaveLength(2);
        expect(markers[0]?.label).toBeUndefined();
        expect(markers[1]?.label).toEqual({ show: false });
    });

    it('GIVEN a hidden label WHEN building THEN the line keeps its name and run', () => {
        const hidden = overlayOf([run(1), close], undefined, HOUR_MS).markLine.data[1];
        expect(hidden).toMatchObject({ name: 'exp-1 — completed', runId: 'run-1b' });
    });

    it('GIVEN no label gap WHEN building THEN every label is shown', () => {
        const markers = overlayOf([run(1), close]).markLine.data;
        expect(markers.every((m) => m.label === undefined)).toBe(true);
    });

    it('GIVEN a category axis WHEN a gap is given THEN labels are left alone', () => {
        const markers = overlayOf([run(1), run(2)], (ms) => `day-${ms}`, HOUR_MS).markLine.data;
        expect(markers.every((m) => m.label === undefined)).toBe(true);
    });
});

describe('experimentOverlay labels at the edge of the axis', () => {
    const at = (i: number): number => run(i).start_ns / 1e6;
    // Labels need two hours, so one hour is half a label.
    const GAP = 2 * HOUR_MS;
    const axis = { min: at(0), max: at(12) };
    const labelAt = (i: number) =>
        overlayOf([run(i)], undefined, GAP, axis).markLine.data[0]?.label;

    it('GIVEN a run closer than half a label to the end WHEN building THEN its name ends at the line', () => {
        expect(labelAt(12)).toEqual({ align: 'right' });
    });

    it('GIVEN a run closer than half a label to the start WHEN building THEN its name starts at the line', () => {
        expect(labelAt(0)).toEqual({ align: 'left' });
    });

    it('GIVEN a run half a label or more from both ends WHEN building THEN its name stays centred', () => {
        expect(labelAt(1)).toBeUndefined();
        expect(labelAt(6)).toBeUndefined();
        expect(labelAt(11)).toBeUndefined();
    });

    it('GIVEN a hidden label at the end WHEN building THEN it stays hidden', () => {
        const late: ExperimentWindow = {
            ...run(12),
            id: 'late',
            start_ns: run(12).start_ns - 60e9,
        };
        const markers = overlayOf([late, run(12)], undefined, GAP, axis).markLine.data;
        expect(markers.map((m) => m.label)).toEqual([{ align: 'right' }, { show: false }]);
    });

    it('GIVEN a name that is moved to end at its line WHEN it would cover the one before THEN it is hidden', () => {
        // The first name takes 9:30 to 11:30, the second would take 10:30 to 12:30.
        const near = { ...run(12), start_ns: run(12).start_ns + 30 * 60e9 };
        const wide = { min: at(0), max: at(13) };
        const first = { ...run(10), start_ns: run(10).start_ns + 30 * 60e9 };
        const markers = overlayOf([first, near], undefined, GAP, wide).markLine.data;
        expect(markers.map((m) => m.label)).toEqual([undefined, { show: false }]);
    });

    it('GIVEN no axis WHEN building THEN names stay centred', () => {
        expect(overlayOf([run(12)], undefined, GAP).markLine.data[0]?.label).toBeUndefined();
    });
});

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

// A band of a run is a light tint, and its name is hidden where names would
// touch: the line at its start says how the run ended without a colour.
describe('the line at the start of a run', () => {
    const lineOf = (...outcomes: (string | null)[]) =>
        overlayOf(
            outcomes.map((outcome, i) => run(i, outcome)),
            undefined,
            HOUR_MS * 100,
        ).markLine.data.map((marker) => marker.lineStyle.type);

    it('GIVEN runs that ended in each way WHEN building THEN each way has a line of its own', () => {
        expect(lineOf('completed', 'failed', 'aborted', null)).toEqual([
            'solid',
            'dashed',
            'dotted',
            'dotted',
        ]);
    });

    it('GIVEN runs on one place that ended in more than one way WHEN building THEN the line is plain', () => {
        const [marker] = overlayOf([run(1), run(2, 'failed')], toDay).markLine.data;
        expect(marker?.lineStyle).toMatchObject({ color: DARK.text, type: 'solid' });
    });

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
