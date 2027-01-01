<script lang="ts">
    // Forecast fan chart: observed line, forecast median and stacked
    // quantile bands (the transparent-lower-series trick), with optional
    // fault windows (markArea), objective thresholds (horizontal markLine)
    // and moment marks (vertical markLine, e.g. peak and recovery). Bands
    // are drawn widest first so narrower ones sit on top. With `stepMs` each
    // value is level over the step it covers, from its own time on.
    import { onMount } from 'svelte';
    import type { EChartsCoreOption } from '#lib/echarts.js';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import { fmtTs } from '#lib/api.js';
    import type { groupedOverlay } from '#lib/overlays.js';
    import { held, stepAt } from '#lib/steps.js';
    import { strong, swatch, tip, tipFormatter } from '#lib/tooltip.js';
    import EChart from './EChart.svelte';

    export interface FanBand {
        /** Coverage level in (0, 1), e.g. 0.8 for the 10–90 % band. */
        level: number;
        lower: (number | null)[];
        upper: (number | null)[];
    }
    export interface FanSeries {
        /** Epoch ms, shared by every array below. */
        ts: number[];
        observed: (number | null)[];
        median?: (number | null)[];
        bands?: FanBand[];
    }

    let {
        series,
        stepMs,
        windows = [],
        named,
        thresholds = [],
        marks = [],
        name = 'observed',
        unit = '',
        height = 260,
        id,
        overlay = null,
        overlayRows = 1,
        axis,
        limits = {},
        onclick,
        label = 'Observed series with its forecast and quantile band',
    }: {
        series: FanSeries;
        /** How long a value covers, when it is all that happened in that time. */
        stepMs?: number;
        windows?: { from: number; to: number; color?: string }[];
        /** A time that has a name of its own above the plot, on a light background. */
        named?: { from: number; to: number; label: string };
        thresholds?: { value: number; label?: string }[];
        marks?: { at: number; label?: string }[];
        /** What the observed line is called in the tooltip. */
        name?: string;
        unit?: string;
        height?: number;
        id?: string;
        /** One more series over the chart, such as the runs of `groupedOverlay`. */
        overlay?: ReturnType<typeof groupedOverlay>;
        /** How many rows of names the overlay has above the plot. */
        overlayRows?: number;
        /** The ends of the time axis, when they are not those of the series. */
        axis?: { min: number; max: number };
        /** Where the chart is cut off: a line leaves it there. */
        limits?: { min?: number; max?: number };
        onclick?: (params: { componentType?: string; data?: unknown }) => void;
        /** Accessible name of the chart. */
        label?: string;
    } = $props();

    // The chart is drawn in the colours of the theme in force.
    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const t = $derived(chartTokens(theme));

    // Each mark has its name on a line of its own above the plot, and the unit
    // is above them all: on a phone they are too close to stand side by side.
    const MARK_LINE = 14;
    // The names of the runs of an overlay stand on one line of their own.
    const RUN_NAMES = 16;
    /** The lines of the overlay, over which the marks have theirs. */
    const overlayPx = $derived(overlay ? overlayRows * RUN_NAMES : 0);

    function pairs(values: (number | null)[]): [number, number | null][] {
        if (stepMs) return held(series.ts, values, stepMs);
        return series.ts.map((x, i) => [x, values[i] ?? null]);
    }

    const step = $derived(stepMs ? ('end' as const) : undefined);

    /** The observed line. A reading with a gap on both sides is no line, so it
        is a dot of its own. */
    function readings(values: (number | null)[]) {
        if (stepMs) return pairs(values);
        const there = (i: number) => values[i] != null;
        return pairs(values).map((point, i) =>
            there(i) && !there(i - 1) && !there(i + 1)
                ? { value: point, symbol: 'circle', symbolSize: 4 }
                : point,
        );
    }

    interface TipRow {
        color?: unknown;
        seriesName?: string;
        axisValue?: unknown;
        axisValueLabel?: string;
        value?: unknown;
    }

    function shown(value: unknown): string {
        const y = Array.isArray(value) ? value[1] : value;
        if (typeof y !== 'number' || !Number.isFinite(y)) return '–';
        return String(Number(y.toPrecision(6)));
    }

    // The series name and the unit come from the lake: the tooltip is
    // built of text, with the dot of each series in its colour (a
    // neutral dot where the colour is a gradient or missing).
    const pointTip = (params: unknown) => {
        const rows = (Array.isArray(params) ? params : [params]) as TipRow[];
        const lines = rows.map((r) => [
            swatch(r.color),
            r.seriesName,
            ': ',
            strong(shown(r.value)),
            ' ',
            unit,
        ]);
        return tip(rows[0]?.axisValueLabel, ...lines);
    };

    /** The values of the step under the pointer, and the time it covers. A point
        may be the end of the step before, so they are read from the series. */
    const stepTip = (params: unknown) => {
        const rows = (Array.isArray(params) ? params : [params]) as TipRow[];
        const i = stepAt(series.ts, Number(rows[0]?.axisValue));
        const from = series.ts[i];
        if (from === undefined || !stepMs) return pointTip(params);
        const covered = `${fmtTs(from * 1e6)} to ${fmtTs((from + stepMs) * 1e6)}`;
        const valueOf = (row: TipRow) =>
            (row.seriesName === name ? series.observed : series.median)?.[i];
        return pointTip(
            rows.map((row) => ({ ...row, axisValueLabel: covered, value: valueOf(row) })),
        );
    };

    /** The name ends where the time does, so it stays in the chart on a phone. */
    const namedArea = ({ from, to, label }: { from: number; to: number; label: string }) => [
        {
            name: label,
            xAxis: from,
            // Thinned out as a colour: a label takes the opacity of its area over.
            itemStyle: { color: `${t.accent}14` },
            label: {
                position: ['100%', -(5 + overlayPx + marks.length * MARK_LINE)],
                align: 'right',
                verticalAlign: 'bottom',
                color: t.text,
                fontSize: t.font.size.xs,
            },
        },
        { xAxis: to },
    ];

    const option: EChartsCoreOption = $derived.by(() => {
        const bands = [...(series.bands ?? [])].sort((a, b) => b.level - a.level);
        const bandSeries = bands.flatMap((b, i) => {
            const alpha = 0.12 + (0.25 * (i + 1)) / Math.max(bands.length, 1);
            const stack = `band-${b.level}`;
            return [
                {
                    name: `q${b.level}-lower`,
                    type: 'line',
                    data: pairs(b.lower),
                    step,
                    stack,
                    lineStyle: { opacity: 0 },
                    symbol: 'none',
                    silent: true,
                    tooltip: { show: false },
                },
                {
                    name: `${Math.round(b.level * 100)} % band`,
                    type: 'line',
                    data: pairs(
                        b.upper.map((hi, j) => {
                            const lo = b.lower[j];
                            return lo == null || hi == null ? null : hi - lo;
                        }),
                    ),
                    step,
                    stack,
                    lineStyle: { opacity: 0 },
                    symbol: 'none',
                    areaStyle: { color: t.accent, opacity: alpha },
                    tooltip: { show: false },
                },
            ];
        });
        const observed = {
            id: 'observed',
            name,
            type: 'line',
            data: readings(series.observed),
            step,
            lineStyle: { color: t.text, width: 1.6 },
            itemStyle: { color: t.text },
            symbol: 'none',
            markArea:
                windows.length > 0 || named
                    ? {
                          silent: true,
                          data: [
                              ...windows.map((w) => [
                                  {
                                      xAxis: w.from,
                                      itemStyle: { color: w.color ?? t.warn, opacity: 0.12 },
                                  },
                                  { xAxis: w.to },
                              ]),
                              ...(named ? [namedArea(named)] : []),
                          ],
                      }
                    : undefined,
            markLine:
                thresholds.length + marks.length > 0
                    ? {
                          silent: true,
                          symbol: 'none',
                          lineStyle: { color: t.fail, type: 'dashed' },
                          // With no colour of its own a label gets an outline.
                          label: {
                              color: t.text,
                              formatter: (p: { name?: string }) => p.name ?? '',
                          },
                          data: [
                              ...thresholds.map((th) => ({
                                  name: th.label ?? '',
                                  yAxis: th.value,
                              })),
                              ...marks.map((m, i) => ({
                                  name: m.label ?? '',
                                  xAxis: m.at,
                                  label: { distance: 5 + overlayPx + i * MARK_LINE },
                                  lineStyle: { color: t.accent, type: 'dotted' },
                              })),
                          ],
                      }
                    : undefined,
        };
        const median = series.median
            ? [
                  {
                      name: 'forecast',
                      type: 'line',
                      data: pairs(series.median),
                      step,
                      lineStyle: { color: t.accent, width: 1.6, type: 'dashed' },
                      itemStyle: { color: t.accent },
                      symbol: 'none',
                  },
              ]
            : [];
        const names = (marks.length + (named ? 1 : 0)) * MARK_LINE + overlayPx;
        return {
            // Room above the plot for the names, and for the unit over them.
            grid: {
                left: 48,
                right: 16,
                top: 24 + names,
                bottom: 28,
            },
            tooltip: { trigger: 'axis', formatter: tipFormatter(stepMs ? stepTip : pointTip) },
            xAxis: { type: 'time', axisLabel: { hideOverlap: true }, ...axis },
            yAxis: {
                type: 'value',
                name: unit,
                nameGap: 10 + names,
                scale: true,
                ...limits,
            },
            series: [...bandSeries, observed, ...median, ...(overlay ? [overlay] : [])],
        };
    });
</script>

<EChart {option} {height} {id} {label} {onclick} />
