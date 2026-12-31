// Experiment-run chart overlays (research pattern 2): runs overlapping the
// visible window render as outcome-coloured markArea bands plus a markLine
// at each run's start, solid, dashed or dotted by outcome; clicking a
// band/line navigates to the run.
//
// One helper, used by the Metrics page. Attach the returned series to any
// chart with a time x-axis (for a category axis, pass `toX` mapping ms →
// the category label, e.g. the day string). The colours come from the
// tokens of the theme the chart is drawn in. On a day axis a band has no
// width, so the Overview draws its runs per day as bars split by outcome
// (`outcomeBars`), under the same legend.

import { BAND, STRIPES } from '#lib/chart-theme.js';
import type { chartTokens, EChartsCoreOption } from '#lib/echarts.js';
import type { LegendItem, LegendMark } from '#lib/legend.js';
import { RUN_TONE, runTone, type Tone } from '#lib/tone.js';
import type { DayRuns, ExperimentWindow } from '#lib/types.js';

type Series = EChartsCoreOption['series'] extends Array<infer S> ? S : Record<string, unknown>;

/** The tokens an overlay is drawn with. */
export type OverlayTokens = Pick<ReturnType<typeof chartTokens>, 'text' | 'font'>;

/** The colour of each tone: one that people with colour blindness can tell apart. */
const TONE_COLOR = { ok: BAND.good, warn: BAND.fair, fail: BAND.poor } as const;

function toneColor(tone: Tone, t: OverlayTokens): string {
    return tone === 'neutral' ? t.text : TONE_COLOR[tone];
}

/** Outcome → band color in the tokens `t`, in the tone of its verdict. */
export function outcomeColor(outcome: string | null, t: OverlayTokens): string {
    return toneColor(runTone(outcome) ?? 'neutral', t);
}

/** What a run that has not ended is called in the legend; its band is neutral. */
const NOT_ENDED = 'not ended';

/** The statuses of the runs drawn in `tone`. A run with no status yet is neutral. */
function toneWords(tone: Tone): string[] {
    const statuses = Object.keys(RUN_TONE).filter((status) => RUN_TONE[status] === tone);
    return tone === 'neutral' ? [...statuses, NOT_ENDED] : statuses;
}

/**
 * The legend of the band colours: each colour with the statuses of the
 * runs it is drawn for. A run with no status yet has the neutral colour.
 */
export function outcomeLegend(t: OverlayTokens): LegendItem[] {
    const tones: Tone[] = ['ok', 'warn', 'fail', 'neutral'];
    return tones.flatMap((tone) => {
        const words = toneWords(tone);
        return words.length === 0 ? [] : [{ label: words.join(', '), color: toneColor(tone, t) }];
    });
}

/** The legend of `outcomeBars`: the failed part has stripes, there as in the bar. */
export const outcomeBarLegend = (t: OverlayTokens): LegendItem[] =>
    outcomeLegend(t).map((item) =>
        item.color === BAND.poor ? { ...item, mark: 'stripes' } : item,
    );

/** How the line at the start of a run is drawn, by its outcome. */
const LINES = {
    ok: { type: 'solid', mark: 'line' },
    warn: { type: 'dashed', mark: 'dashed' },
    fail: { type: 'dashed', mark: 'dashed' },
    neutral: { type: 'dotted', mark: 'dotted' },
} as const satisfies Record<Tone, { type: string; mark: LegendMark }>;

const lineOf = (outcome: string | null) => LINES[runTone(outcome) ?? 'neutral'];

/** The legend of `experimentOverlay`: each line with the statuses it is drawn for. */
export const outcomeLineLegend = (t: OverlayTokens): LegendItem[] =>
    outcomeLegend(t).map((item) => ({
        ...item,
        mark: lineOf(item.label.split(', ')[0] ?? null).mark,
    }));

/** The parts of a bar of runs, bottom up: each count of `DayRuns` and its tone. */
const PARTS: { key: 'pass' | 'fail' | 'no_evidence'; tone: Tone }[] = [
    { key: 'pass', tone: 'ok' },
    { key: 'fail', tone: 'fail' },
    { key: 'no_evidence', tone: 'neutral' },
];

/**
 * The runs of each day as one bar, split by outcome: the runs that passed,
 * failed, or prove nothing. Each part has the colour and the words of its
 * item of `outcomeBarLegend`, in the tokens `t`.
 */
export function outcomeBars(days: DayRuns[], t: OverlayTokens): Series[] {
    return PARTS.map(
        ({ key, tone }) =>
            ({
                type: 'bar',
                name: toneWords(tone).join(', '),
                stack: 'runs',
                data: days.map((day) => day[key]),
                itemStyle: {
                    color: toneColor(tone, t),
                    ...(tone === 'fail' ? { decal: STRIPES } : {}),
                },
                barMaxWidth: 44,
            }) as Series,
    );
}

const shortName = (r: ExperimentWindow) => r.name ?? r.id ?? '(run)';

type X = number | string;

/** Runs that start on the same x value (one day column, one instant). */
function groupByX(runs: ExperimentWindow[], toX: (ms: number) => X): Map<X, ExperimentWindow[]> {
    const groups = new Map<X, ExperimentWindow[]>();
    for (const r of runs) {
        const x = toX(r.start_ns / 1e6);
        groups.set(x, [...(groups.get(x) ?? []), r]);
    }
    return groups;
}

/** One start marker per x: a lone run is named, a group is counted. */
function startMarker(x: X, group: ExperimentWindow[], t: OverlayTokens): Record<string, unknown> {
    const colors = new Set(group.map((r) => outcomeColor(r.outcome, t)));
    const [only] = group;
    // Runs that ended in more than one way have a plain line: their label counts them.
    const mixed = colors.size !== 1 || only === undefined;
    const color = mixed ? t.text : [...colors][0];
    const type = mixed ? 'solid' : lineOf(only.outcome).type;
    const base = { xAxis: x, lineStyle: { color, type, width: 1.5 } };
    if (group.length !== 1 || only === undefined) {
        return { ...base, name: `${group.length} runs`, runId: null };
    }
    return { ...base, name: `${shortName(only)} — ${only.outcome ?? 'unknown'}`, runId: only.id };
}

/** The width of one run label in pixels. A longer name is cut. */
const LABEL_PX = 160;

/** The ends of a time axis, in epoch ms. */
export interface TimeAxis {
    min: number;
    max: number;
}

/** The time that one run label covers on `axis`, drawn `plotPx` pixels wide. */
export function labelGap(axis: TimeAxis, plotPx: number): number {
    return (axis.max - axis.min) * (LABEL_PX / Math.max(plotPx, LABEL_PX));
}

/**
 * Which labels to show so that no two are closer than `minGap`: walking
 * left to right, a label is shown when it is clear of the last shown one.
 * The flags keep the order of `xs`.
 */
export function spacedLabels(xs: number[], minGap: number): boolean[] {
    const order = xs.map((_, i) => i).sort((a, b) => (xs[a] ?? 0) - (xs[b] ?? 0));
    const shown = xs.map(() => true);
    let last = -Infinity;
    for (const i of order) {
        const x = xs[i] ?? 0;
        shown[i] = x - last >= minGap;
        if (shown[i]) last = x;
    }
    return shown;
}

/**
 * How to anchor a label so it stays inside the chart: a label is centred
 * on its line, so closer than half a label to an end it would be cut off.
 */
function edgeAlign(x: number, minGap: number, axis: TimeAxis | undefined): 'left' | 'right' | null {
    if (axis === undefined) return null;
    if (axis.max - x < minGap / 2) return 'right';
    if (x - axis.min < minGap / 2) return 'left';
    return null;
}

/** Where a label begins that is anchored at `x` as `align` says. */
function labelStart(x: number, width: number, align: 'left' | 'right' | null): number {
    if (align === 'left') return x;
    return align === 'right' ? x - width : x - width / 2;
}

/**
 * Hide the labels that would run into a neighbour, and keep the shown
 * ones inside `axis`. Lines and names stay.
 */
function thinLabels(
    markers: Record<string, unknown>[],
    minGap: number,
    axis?: TimeAxis,
): Record<string, unknown>[] {
    const xs = markers.map((m) => m.xAxis);
    if (!xs.every((x) => typeof x === 'number')) return markers;
    const aligns = xs.map((x) => edgeAlign(x, minGap, axis));
    const shown = spacedLabels(
        xs.map((x, i) => labelStart(x, minGap, aligns[i] ?? null)),
        minGap,
    );
    return markers.map((m, i) => {
        if (!shown[i]) return { ...m, label: { show: false } };
        const align = aligns[i] ?? null;
        return align === null ? m : { ...m, label: { align } };
    });
}

/**
 * A silent series carrying the overlay, in the tokens `t`. `toX` converts
 * epoch ms to the x-axis value (identity for time axes; day-string for
 * category axes).
 * On a time axis, `labelGap` hides the name of a run that starts closer
 * than that to the last named one; hovering its line still names it.
 * With `axis`, a name at an end of the axis is anchored to stay inside.
 */
export function experimentOverlay(
    runs: ExperimentWindow[],
    t: OverlayTokens,
    toX: (ms: number) => X = (ms) => ms,
    labelGap = 0,
    axis?: TimeAxis,
): Series | null {
    if (runs.length === 0) return null;
    const markers = [...groupByX(runs, toX)].map(([x, group]) => startMarker(x, group, t));
    return {
        type: 'line',
        data: [],
        silent: false,
        markArea: {
            silent: false,
            data: runs.map((r) => [
                {
                    xAxis: toX(r.start_ns / 1e6),
                    runId: r.id,
                    itemStyle: { color: `${outcomeColor(r.outcome, t)}1a` }, // ~10% opacity
                },
                { xAxis: toX(r.end_ns / 1e6) },
            ]),
        },
        markLine: {
            silent: false,
            symbol: 'none',
            // Upright above the line: a label inside a vertical line turns
            // with it, and runs on one x drew their names over each other.
            label: {
                show: true,
                position: 'end',
                fontSize: t.font.size.xs,
                color: t.text,
                width: LABEL_PX,
                overflow: 'truncate',
                formatter: (p: { name?: string }) => p.name ?? '',
            },
            data: labelGap > 0 ? thinLabels(markers, labelGap, axis) : markers,
        },
    } as Series;
}

/** The width in which runs are counted as one group, in pixels. */
const GROUP_PX = 80;
/** The row of names over the row of counts, in pixels above the plot. */
const NAME_ROW = 21;
/** Under the lines and the bands of a chart, which have the layer 2. */
const UNDER = 1;

/** `runs` in groups that each begin within `gap` ms, the oldest first. */
function closeTogether(runs: ExperimentWindow[], gap: number): ExperimentWindow[][] {
    const groups: ExperimentWindow[][] = [];
    for (const run of runs.toSorted((a, b) => a.start_ns - b.start_ns)) {
        const group = groups.at(-1);
        const [first] = group ?? [];
        if (group && first && (run.start_ns - first.start_ns) / 1e6 < gap) group.push(run);
        else groups.push([run]);
    }
    return groups;
}

/** The legend of the plain line of `groupedOverlay`. */
export const groupLegend = (t: OverlayTokens): LegendItem => ({
    label: 'several tests, counted above',
    color: t.text,
    mark: 'line',
});

/**
 * The runs over a chart whose lines matter more than they do: a thin line at
 * the start of each, under everything else. Runs close together have one line
 * and their count. Only the run `named` has a name, on a row over the counts,
 * and its time is shaded. `plotPx` is the width of the plot.
 */
export function groupedOverlay(
    runs: ExperimentWindow[],
    t: OverlayTokens,
    axis: TimeAxis,
    plotPx: number,
    named?: string,
): Series | null {
    const startOf = (run: ExperimentWindow) => run.start_ns / 1e6;
    const inside = runs.filter((run) => startOf(run) >= axis.min && startOf(run) <= axis.max);
    if (inside.length === 0) return null;
    const msPerPx = (axis.max - axis.min) / Math.max(plotPx, 1);
    const lineAt = (run: ExperimentWindow, labelPx: number) => {
        const x = startOf(run);
        const align = edgeAlign(x, labelPx * msPerPx, axis);
        return { xAxis: x, label: { show: true, ...(align ? { align } : {}) } };
    };
    // The colour is thinned out, not the line: a label takes its opacity over.
    const thin = (color: string) => ({ color: `${color}99`, width: 1 });
    const others = closeTogether(
        inside.filter((run) => run.id !== named),
        GROUP_PX * msPerPx,
    ).flatMap((group) => {
        const [first] = group;
        if (!first) return [];
        const color = outcomeColor(first.outcome, t);
        if (group.length === 1) {
            const name = `${shortName(first)} — ${first.outcome ?? NOT_ENDED}`;
            const lineStyle = { ...thin(color), type: lineOf(first.outcome).type };
            const at = { ...lineAt(first, GROUP_PX), label: { show: false } };
            return [{ ...at, name, runId: first.id, lineStyle }];
        }
        const lineStyle = { ...thin(t.text), type: 'solid' as const };
        return [
            { ...lineAt(first, GROUP_PX), name: `${group.length} tests`, runId: null, lineStyle },
        ];
    });
    const spoken = inside.filter((run) => run.id === named);
    const names = spoken.map((run) => {
        const at = lineAt(run, LABEL_PX);
        return {
            ...at,
            label: { ...at.label, distance: NAME_ROW },
            name: shortName(run),
            runId: run.id,
            lineStyle: {
                color: outcomeColor(run.outcome, t),
                type: lineOf(run.outcome).type,
                width: 1.5,
            },
        };
    });
    return {
        type: 'line',
        data: [],
        silent: false,
        z: UNDER,
        markArea: {
            z: UNDER,
            silent: false,
            data: spoken.map((run) => [
                {
                    xAxis: startOf(run),
                    runId: run.id,
                    itemStyle: { color: `${outcomeColor(run.outcome, t)}1a` },
                },
                { xAxis: run.end_ns / 1e6 },
            ]),
        },
        markLine: {
            z: UNDER,
            silent: false,
            symbol: 'none',
            label: {
                show: true,
                position: 'end',
                fontSize: t.font.size.xs,
                color: t.text,
                width: LABEL_PX,
                overflow: 'truncate',
                formatter: (p: { name?: string }) => p.name ?? '',
            },
            data: [...others, ...names],
        },
    } as Series;
}

/** Extract the experiment id from an ECharts click on a markArea/markLine. */
export function overlayRunId(params: { componentType?: string; data?: unknown }): string | null {
    if (params.componentType !== 'markArea' && params.componentType !== 'markLine') return null;
    const d = params.data;
    // markArea clicks report the first edge object; markLine clicks the datum.
    const id =
        d && typeof d === 'object' && !Array.isArray(d)
            ? (d as { runId?: string | null }).runId
            : Array.isArray(d)
              ? (d[0] as { runId?: string | null } | undefined)?.runId
              : null;
    return id ?? null;
}
