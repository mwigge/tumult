// Experiment-run chart overlays (research pattern 2): the runs that began in
// the visible window are a thin line each at their start, solid, dashed or
// dotted by outcome, and runs close together are one line with their count.
// Clicking the line of one run navigates to it.
//
// One helper, used by both charts of the Metrics page. Attach the returned
// series to any chart with a time x-axis. The colours come from the tokens of
// the theme the chart is drawn in. On a day axis a line says little, so the
// Overview draws its runs per day as bars split by outcome (`outcomeBars`),
// under the same legend.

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

/** The legend of the lines of `groupedOverlay`: each line with the statuses it is drawn for. */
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

/** The width of one run label in pixels. A longer name is cut. */
const LABEL_PX = 160;

/** The ends of a time axis, in epoch ms. */
export interface TimeAxis {
    min: number;
    max: number;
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
