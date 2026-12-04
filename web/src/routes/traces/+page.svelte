<script lang="ts">
    import { page } from '$app/state';
    import { goto } from '$app/navigation';
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtDuration, shortId } from '#lib/api.js';
    import type { TraceDurations, TraceRow } from '#lib/types.js';
    import StatusBadge from '#lib/components/StatusBadge.svelte';
    import RangeSwitch from '#lib/components/RangeSwitch.svelte';
    import EChart from '#lib/components/EChart.svelte';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import { strong, tip, tipFormatter } from '#lib/tooltip.js';
    import type { EChartsCoreOption } from '#lib/echarts.js';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import { onRow } from '#lib/rows.js';
    import { DRILL_RANGES, keepRange } from '#lib/ranges.js';

    const filters = $derived({
        range: page.url.searchParams.get('range') ?? '24h',
        service: page.url.searchParams.get('service') ?? '',
        min_duration_ms: page.url.searchParams.get('min_duration_ms') ?? '',
        outcome: page.url.searchParams.get('outcome') ?? '',
        attr: page.url.searchParams.get('attr') ?? '',
        attr_not: page.url.searchParams.get('attr_not') ?? '',
    });

    let rows: TraceRow[] | null = $state(null);
    let durations: TraceDurations | null = $state(null);
    let maxDuration = $state(1);
    let error: string | null = $state(null);

    // The chart is drawn in the colours of the theme in force.
    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const tokens = $derived(chartTokens(theme));

    $effect(() => {
        // Touch every filter so the effect re-runs on any change; debounce for
        // the free-text inputs.
        const params = { ...filters };
        let cancelled = false;
        rows = null;
        error = null;
        const t = setTimeout(() => {
            api.traces(params)
                .then((r) => {
                    if (cancelled) return;
                    // Slowest first (sorted here: array callbacks inside $derived lose
                    // their contextual types under svelte-check).
                    rows = [...r.traces].sort((x, y) => y.duration_ns - x.duration_ns);
                    maxDuration = rows[0]?.duration_ns ?? 1;
                })
                .catch((e) => !cancelled && (error = String(e)));
            api.traceDurations(params.range)
                .then((d) => !cancelled && (durations = d))
                .catch(() => {});
        }, 200);
        return () => {
            cancelled = true;
            clearTimeout(t);
        };
    });

    function setFilter(key: string, value: string) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(page.url.searchParams.toString());
        if (value) params.set(key, value);
        else params.delete(key);
        goto(`?${params}`, { replace: true, reset: false });
    }

    const scatterOption: EChartsCoreOption = $derived.by(() => {
        if (!durations || durations.points.length === 0) return {};
        // Each line is named at its right end. p95 and p99 are often the same,
        // so p95 is named below its line and the others above theirs.
        const markLines = [
            { v: durations.p50_ms, label: 'p50', color: tokens.text, side: 'insideEndTop' },
            { v: durations.p95_ms, label: 'p95', color: tokens.warn, side: 'insideEndBottom' },
            { v: durations.p99_ms, label: 'p99', color: tokens.fail, side: 'insideEndTop' },
        ].filter((l) => l.v !== null);
        const data: [number, number, string][] = durations.points.map((p) => [
            p.ts_ns / 1e6,
            p.duration_ms,
            p.trace_id,
        ]);
        return {
            grid: { left: 64, right: 24, top: 20, bottom: 24 },
            tooltip: {
                formatter: tipFormatter((p: { data?: [number, number, string] }) => {
                    const d = p.data;
                    if (!d) return null;
                    return tip(
                        d[2],
                        new Date(d[0]).toLocaleString(),
                        strong(`${d[1].toFixed(0)}ms`),
                    );
                }),
            },
            xAxis: { type: 'time' },
            yAxis: {
                type: 'log',
                name: 'duration ms',
                nameTextStyle: { color: tokens.text },
            },
            series: [
                {
                    type: 'scatter',
                    symbolSize: 9,
                    itemStyle: { color: tokens.accent },
                    data,
                    markLine: {
                        silent: true,
                        symbol: 'none',
                        label: { color: tokens.text, formatter: '{b}' },
                        lineStyle: { type: 'dashed' },
                        data: markLines.map((l) => ({
                            name: l.label,
                            yAxis: l.v,
                            label: { position: l.side },
                            lineStyle: { color: l.color, type: 'dashed' },
                        })),
                    },
                },
            ],
        };
    });

    // A trace opened from the list or the chart keeps the range of the page.
    const traceHref = (id: string) =>
        keepRange(`/traces/${encodeURIComponent(id)}`, page.url.searchParams.get('range'));

    function onPoint(params: { data?: unknown }) {
        const d = params.data as [number, number, string] | undefined;
        if (d?.[2]) goto(traceHref(d[2]));
    }
</script>

<PageHeader
    title="Traces"
    sub={rows ? `${rows.length} trace${rows.length === 1 ? '' : 's'}` : 'slowest first'}
>
    <div class="controls">
        <select
            aria-label="Outcome"
            value={filters.outcome}
            onchange={(e) => setFilter('outcome', e.currentTarget.value)}
        >
            <option value="">all outcomes</option>
            <option value="completed">completed</option>
            <option value="deviated">deviated</option>
            <option value="failed">failed</option>
            <option value="aborted">aborted</option>
            <option value="interrupted">interrupted</option>
            <option value="halted">halted</option>
            <option value="incomplete">incomplete</option>
        </select>
        <input
            type="search"
            aria-label="Service"
            placeholder="service…"
            value={filters.service}
            oninput={(e) => setFilter('service', e.currentTarget.value)}
        />
        <input
            type="number"
            min="0"
            aria-label="Shortest duration in ms"
            placeholder="min ms"
            style="width: 90px"
            value={filters.min_duration_ms}
            oninput={(e) => setFilter('min_duration_ms', e.currentTarget.value)}
        />
        <RangeSwitch
            value={filters.range}
            ranges={DRILL_RANGES}
            onchange={(r) => setFilter('range', r)}
        />
    </div>
</PageHeader>

{#if filters.attr || filters.attr_not}
    <div class="facet-chips">
        {#if filters.attr}
            <button class="chip" title="remove filter" onclick={() => setFilter('attr', '')}>
                ⊕ {filters.attr} <span class="x">×</span>
            </button>
        {/if}
        {#if filters.attr_not}
            <button class="chip" title="remove filter" onclick={() => setFilter('attr_not', '')}>
                ⊖ {filters.attr_not} <span class="x">×</span>
            </button>
        {/if}
    </div>
{/if}

<Panel>
    {#if durations && durations.points.length > 0}
        <EChart
            id="trace-durations"
            option={scatterOption}
            height={220}
            onclick={onPoint}
            label="Root-span durations over time"
        />
    {:else if rows}
        <State kind="empty">No root-span durations in this window.</State>
    {:else}
        <State kind="loading" height={220} />
    {/if}
</Panel>

<Panel scroll>
    {#if error}
        <State kind="error">Failed to load traces: {error}</State>
    {:else if !rows}
        <State kind="loading" height={240} />
    {:else if rows.length === 0}
        <State kind="empty">No traces match these filters.</State>
    {:else}
        <table class="data">
            <thead>
                <tr>
                    <th>Root span</th><th>Service</th><th>Started</th>
                    <th>Spans</th><th>Errors</th><th style="width: 30%">Duration</th><th>Status</th>
                </tr>
            </thead>
            <tbody>
                {#each rows as row (row.trace_id)}
                    <tr class="clickable" onclick={onRow(() => goto(traceHref(row.trace_id)))}>
                        <td class="mono" title={row.trace_id}
                            ><a class="row-link" href={traceHref(row.trace_id)}
                                >{row.root_name ?? shortId(row.trace_id)}</a
                            ></td
                        >
                        <td class="mono">{row.service_name ?? '—'}</td>
                        <td title={new Date(row.started_ns / 1e6).toISOString()}
                            >{fmtAgo(row.started_ns)}</td
                        >
                        <td class="mono">{row.span_count}</td>
                        <td
                            class="mono"
                            style="color: {row.error_count > 0 ? 'var(--fail)' : 'inherit'}"
                        >
                            {row.error_count}
                        </td>
                        <td>
                            <div class="dur">
                                <div
                                    class="bar"
                                    style="width: {Math.max(
                                        2,
                                        (row.duration_ns / maxDuration) * 100,
                                    )}%"
                                ></div>
                                <span class="mono">{fmtDuration(row.duration_ns)}</span>
                            </div>
                        </td>
                        <td>
                            {#if row.status}
                                <StatusBadge status={row.status} />
                            {:else}
                                <span class="sub">—</span>
                            {/if}
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
    {/if}
</Panel>

<style>
    .controls {
        margin-left: auto;
        display: flex;
        gap: var(--space-2);
        flex-wrap: wrap;
    }
    .facet-chips {
        display: flex;
        gap: var(--space-2);
        margin: -6px 0 var(--space-3);
    }
    .dur {
        display: flex;
        align-items: center;
        gap: var(--space-3);
    }
    .bar {
        height: 6px;
        border-radius: var(--radius-md);
        background: var(--accent-dim);
        flex: 0 1 auto;
        min-width: 2px;
    }
    .dur span {
        margin-left: auto;
        white-space: nowrap;
    }
</style>
