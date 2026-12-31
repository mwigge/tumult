<script lang="ts">
    import { page } from '$app/state';
    import { goto } from '$app/navigation';
    import { onMount } from 'svelte';
    import { api } from '#lib/api.js';
    import type { ExperimentWindow, MetricCatalogEntry, MetricQueryResult } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import ChartLegend from '#lib/components/ChartLegend.svelte';
    import RangeSwitch from '#lib/components/RangeSwitch.svelte';
    import Segmented from '#lib/components/Segmented.svelte';
    import EChart from '#lib/components/EChart.svelte';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import type { EChartsCoreOption } from '#lib/echarts.js';
    import { experimentOverlay, labelGap, outcomeLineLegend, overlayRunId } from '#lib/overlays.js';
    import { RANGE_SECONDS, rangeAxis } from '#lib/ranges.js';
    import OddBehaviour from '#lib/components/OddBehaviour.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import ServiceNumbers from '#lib/components/ServiceNumbers.svelte';
    import State from '#lib/components/State.svelte';

    const INTERVALS = ['5m', '1h', '1d'];
    const CHART_TYPES = ['line', 'area', 'bar'] as const;
    // Room under the legend for the upright run labels.
    const GRID = { left: 56, right: 20, top: 48, bottom: 24 };

    // The chart is drawn in the colours of the theme in force.
    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const tokens = $derived(chartTokens(theme));
    // A series is a name and no verdict: its colour is none of ok, warn or fail.
    const palette = $derived([...tokens.series, ...tokens.extraSeries]);

    const filters = $derived({
        name: page.url.searchParams.get('name') ?? '',
        group_by: page.url.searchParams.get('group_by') ?? '',
        chart: page.url.searchParams.get('chart') ?? 'line',
        interval: page.url.searchParams.get('interval') ?? '1h',
        range: page.url.searchParams.get('range') ?? '24h',
    });

    let catalog: MetricCatalogEntry[] | null = $state(null);
    let selected: MetricCatalogEntry | null = $state(null);
    let result: MetricQueryResult | null = $state(null);
    let error: string | null = $state(null);
    // Series pre-built for the chart at fetch time (array callbacks inside
    // $derived lose their contextual types under svelte-check).
    let series: { name: string; data: [number, number][] }[] = $state([]);
    // Experiment runs overlapping the visible window (chart overlay bands).
    let runs: ExperimentWindow[] = $state([]);
    // The width of the chart in pixels: a phone has room for fewer names.
    let chartWidth = $state(0);

    $effect(() => {
        const name = filters.name;
        const list = catalog;
        selected = (name && list?.find((m) => m.name === name)) || null;
    });

    onMount(() => {
        api.metricsCatalog()
            .then((c) => {
                catalog = c.metrics;
                // Default to the first catalog metric when the URL names none.
                if (!filters.name && c.metrics.length > 0) setFilter('name', c.metrics[0].name);
            })
            .catch((e) => (error = String(e)));
    });

    $effect(() => {
        const params = { ...filters };
        if (!params.name) return;
        let cancelled = false;
        result = null;
        error = null;
        // Overlay runs for the same window; a failure only drops the bands.
        const toNs = Date.now() * 1e6;
        const fromNs = toNs - (RANGE_SECONDS[params.range] ?? 86400) * 1e9;
        api.experimentWindows(Math.floor(fromNs), Math.floor(toNs))
            .then((w) => !cancelled && (runs = w.runs))
            .catch(() => !cancelled && (runs = []));
        api.metricQuery(params)
            .then((r) => {
                if (cancelled) return;
                result = r;
                series = r.series.flatMap((s) => {
                    const label = s.group ?? (r.group_by ? '(none)' : r.name);
                    const out: { name: string; data: [number, number][] }[] = [];
                    if (r.type === 'histogram') {
                        out.push({
                            name: `${label} avg`,
                            data: s.points
                                .filter((p) => p.avg != null)
                                .map((p) => [p.ts * 1000, p.avg as number]),
                        });
                        out.push({
                            name: `${label} p95`,
                            data: s.points
                                .filter((p) => p.p95 != null)
                                .map((p) => [p.ts * 1000, p.p95 as number]),
                        });
                    } else {
                        out.push({
                            name: label,
                            data: s.points
                                .filter((p) => p.v != null)
                                .map((p) => [p.ts * 1000, p.v as number]),
                        });
                    }
                    return out;
                });
            })
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    function setFilter(key: string, value: string) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(page.url.searchParams.toString());
        if (value) params.set(key, value);
        else params.delete(key);
        goto(`?${params}`, { replace: true, reset: false });
    }

    const chartOption: EChartsCoreOption = $derived.by(() => {
        if (series.length === 0) return {};
        const stacked = filters.chart === 'area' && series.length > 1;
        const xs = series.flatMap((s) => s.data.map(([x]) => x));
        // The selected range up to now: one bucket alone would leave the
        // axis to guess, and it guessed days into the future.
        const axis = rangeAxis(filters.range, Date.now(), xs);
        const overlay = experimentOverlay(
            runs,
            tokens,
            undefined,
            labelGap(axis, chartWidth - GRID.left - GRID.right),
            axis,
        );
        return {
            grid: GRID,
            tooltip: { trigger: 'axis' },
            // One line: more series are a click away, and none is over the run labels.
            legend: {
                top: 0,
                type: 'scroll',
                pageTextStyle: { color: tokens.text },
                pageIconColor: tokens.accent,
                pageIconInactiveColor: tokens.axis,
            },
            xAxis: { type: 'time', ...axis },
            yAxis: { type: 'value' },
            series: [
                ...series.map((s, i) => ({
                    name: s.name,
                    type: filters.chart === 'bar' ? 'bar' : 'line',
                    stack: stacked ? 'total' : undefined,
                    areaStyle: filters.chart === 'area' ? {} : undefined,
                    // Sparse series (a single bucket in the window) must still render —
                    // a lone line point without a symbol draws nothing at all.
                    showSymbol: filters.chart !== 'bar',
                    symbol: 'circle',
                    symbolSize: 6,
                    itemStyle: { color: palette[i % palette.length] },
                    data: s.data,
                })),
                ...(overlay ? [overlay] : []),
            ],
        };
    });

    function onChartClick(params: { componentType?: string; data?: unknown }) {
        const id = overlayRunId(params);
        if (id) goto(`/experiments/${encodeURIComponent(id)}`);
    }
</script>

<PageHeader title="Metrics" />

<OddBehaviour />

<ServiceNumbers />

<Panel title="All metrics" tag="section">
    <div class="controls">
        {#if selected}
            <Badge tone="neutral" label={selected.types[0]} />
        {/if}
        <select
            aria-label="Metric"
            value={filters.name}
            onchange={(e) => setFilter('name', e.currentTarget.value)}
        >
            {#if !catalog}
                <option value="">loading…</option>
            {:else}
                {#each catalog as m (m.name)}
                    <option value={m.name}>{m.name}</option>
                {/each}
            {/if}
        </select>
        <select
            aria-label="Group by"
            value={filters.group_by}
            onchange={(e) => setFilter('group_by', e.currentTarget.value)}
            disabled={!selected || selected.dimensions.length === 0}
            title={selected && selected.dimensions.length === 0
                ? 'no attributes on this metric'
                : ''}
        >
            <option value="">no grouping</option>
            {#each selected?.dimensions ?? [] as d (d)}
                <option value={d}>group by {d}</option>
            {/each}
        </select>
        <Segmented
            label="chart type"
            options={CHART_TYPES}
            value={filters.chart}
            onchange={(t) => setFilter('chart', t)}
        />
        <select
            aria-label="Interval"
            value={filters.interval}
            onchange={(e) => setFilter('interval', e.currentTarget.value)}
        >
            {#each INTERVALS as i (i)}
                <option value={i}>{i}</option>
            {/each}
        </select>
        <RangeSwitch value={filters.range} onchange={(r) => setFilter('range', r)} />
    </div>
    {#if error}
        <State kind="error">Failed to load metric: {error}</State>
    {:else if catalog === null || (filters.name && result === null)}
        <State kind="loading" height={320} />
    {:else if catalog.length === 0}
        <State kind="empty">
            No metrics yet. Krönika shows them when your services send OpenTelemetry metrics to it.
        </State>
    {:else if series.length === 0}
        <State kind="empty">No points for this metric in the selected window.</State>
    {:else}
        <div bind:clientWidth={chartWidth}>
            <EChart
                id="metric"
                option={chartOption}
                height={360}
                onclick={onChartClick}
                label="Metric values over time"
            />
        </div>
        {#if runs.length > 0}
            <p class="runs">Runs in this time, by how they ended. The line is the start:</p>
            <ChartLegend id="metric" items={outcomeLineLegend(tokens)} />
        {/if}
    {/if}
</Panel>

{#if result && result.type === 'histogram'}
    <p class="sub" style="margin-top: var(--space-2)">
        histogram points show the bucketed average and an interpolated p95 (approximate within
        buckets, clamped at the last explicit bound).
    </p>
{/if}

<style>
    .runs {
        margin: var(--space-3) 0 0;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .controls {
        display: flex;
        gap: var(--space-2);
        margin-bottom: var(--space-3);
        flex-wrap: wrap;
        align-items: center;
    }
</style>
