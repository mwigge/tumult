<script lang="ts">
    import { page } from '$app/state';
    import { goto } from '$app/navigation';
    import { onMount } from 'svelte';
    import { api } from '#lib/api.js';
    import type { Overview } from '#lib/types.js';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import { shareLegend, sliceColors } from '#lib/shares.js';
    import type { LegendItem } from '#lib/legend.js';
    import { outcomeBarLegend, outcomeBars } from '#lib/overlays.js';
    import AttentionLine from '#lib/components/AttentionLine.svelte';
    import ChartLegend from '#lib/components/ChartLegend.svelte';
    import KpiCard from '#lib/components/KpiCard.svelte';
    import RangeSwitch from '#lib/components/RangeSwitch.svelte';
    import EChart from '#lib/components/EChart.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    const range = $derived(page.url.searchParams.get('range') ?? '24h');

    let data: Overview | null = $state(null);
    let error: string | null = $state(null);

    // The charts are drawn in the colours of the theme in force.
    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const tokens = $derived(chartTokens(theme));

    $effect(() => {
        let cancelled = false;
        data = null;
        error = null;
        api.overview(range)
            .then((d) => !cancelled && (data = d))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    function setRange(r: string) {
        goto(`?range=${r}`, { replace: true, reset: false });
    }

    const dayStr = (ts: number) => new Date(ts * 1000).toISOString().slice(0, 10);

    /** Calendar hues, from no run to the busiest day of the range. */
    const calendarHues = $derived([tokens.hover, tokens.accentDim, tokens.accent]);
    const busiest = $derived.by(() =>
        Math.max(1, ...(data?.experiments_per_day ?? []).map((p) => p.v)),
    );

    // What the colours of the per-day chart stand for: the outcome of the
    // runs of each part of a bar, or the two ends of the calendar scale.
    const perDayLegend: LegendItem[] = $derived.by(() => {
        if (range === '24h') return [{ label: 'runs by outcome:' }, ...outcomeBarLegend(tokens)];
        return [
            { label: 'runs per day:' },
            { label: '0', color: calendarHues[0] },
            { label: String(busiest), color: calendarHues[calendarHues.length - 1] },
        ];
    });

    const perDayOption = $derived.by(() => {
        if (!data) return {};
        const points = data.experiments_per_day;
        if (range === '24h') {
            // One bar a day, split by outcome. A band of one run would have
            // no width on a day column, so the parts count the runs.
            return {
                tooltip: {},
                grid: { left: 40, right: 12, top: 26, bottom: 26 },
                xAxis: axisCat(points.map((p) => dayStr(p.ts))),
                yAxis: axisVal('runs'),
                series: outcomeBars(points, tokens),
            };
        }
        const from = dayStr(data.from_ns / 1_000_000_000);
        const to = dayStr(data.to_ns / 1_000_000_000);
        return {
            tooltip: {},
            visualMap: {
                min: 0,
                max: busiest,
                show: false,
                inRange: { color: calendarHues },
            },
            calendar: {
                range: [from, to],
                top: 34,
                left: 44,
                right: 12,
                cellSize: ['auto', 16],
                splitLine: { lineStyle: { color: tokens.axis } },
                itemStyle: { color: 'transparent', borderColor: tokens.axis },
                dayLabel: { color: tokens.text },
                monthLabel: { color: tokens.text },
                yearLabel: { show: false },
            },
            series: [
                {
                    type: 'heatmap',
                    coordinateSystem: 'calendar',
                    data: points.map((p) => [dayStr(p.ts), p.v]),
                },
            ],
        };
    });

    // The largest first: the slices go round in the order of the legend.
    const faults = $derived.by(() =>
        (data?.faults ?? [])
            .map((f) => ({
                name: f.fault_subtype ? `${f.fault_type} / ${f.fault_subtype}` : f.fault_type,
                value: f.count,
            }))
            .toSorted((a, b) => b.value - a.value),
    );

    const faultsOption = $derived({
        tooltip: { trigger: 'item' },
        color: sliceColors(tokens),
        series: [
            {
                type: 'pie',
                radius: ['58%', '88%'],
                itemStyle: { borderColor: tokens.panel, borderWidth: 2 },
                label: { show: false },
                data: faults,
            },
        ],
    });

    function axisCat(data: string[]) {
        return {
            type: 'category',
            data,
            axisTick: { show: false },
        };
    }
    function axisVal(name: string) {
        return {
            type: 'value',
            name,
            nameTextStyle: { color: tokens.text },
            minInterval: 1,
        };
    }
</script>

<PageHeader title="Overview" sub="resilience for the selected window">
    <div style="margin-left: auto">
        <RangeSwitch value={range} onchange={setRange} />
    </div>
</PageHeader>

<AttentionLine />

{#if error}
    <State kind="error" panel>Failed to load overview: {error}</State>
{:else if !data}
    <div class="grid kpis waiting">
        {#each [0, 1, 2, 3, 4] as i (i)}
            <State kind="loading" height={92} />
        {/each}
    </div>
    <State kind="loading" height={260} />
{:else}
    <div class="grid kpis">
        {#each data.kpis as kpi (kpi.name)}
            <KpiCard {kpi} />
        {/each}
    </div>

    <div class="grid cols-2" style="margin-top: var(--space-4)">
        <Panel title="Runs per day">
            {#if data.experiments_per_day.length === 0}
                <State kind="empty">No runs in this window.</State>
            {:else}
                <EChart
                    id="per-day"
                    option={perDayOption}
                    label={range === '24h'
                        ? 'Count of runs per day. Each bar is split by outcome in the colours of the legend.'
                        : 'Count of runs per day as a calendar.'}
                    height={range === '24h' ? 220 : 200}
                />
                {#if perDayLegend.length > 0}
                    <ChartLegend id="per-day" items={perDayLegend} />
                {/if}
            {/if}
        </Panel>
        <Panel title="Fault injections">
            {#if data.faults.length === 0}
                <State kind="empty">No fault injection step was recorded in this window.</State>
            {:else}
                <EChart
                    id="faults"
                    option={faultsOption}
                    height={220}
                    label="Fault injection steps per kind and plugin"
                />
                <ChartLegend id="faults" items={shareLegend(faults, tokens)} />
            {/if}
        </Panel>
    </div>

    <Panel title="Target systems" style="margin-top: var(--space-4)" scroll>
        {#if data.targets.length === 0}
            <State kind="empty">
                No run in this window names a target system. A run shows here when its experiment
                names its target.
            </State>
        {:else}
            {const max = $derived(Math.max(...data.targets.map((t) => t.experiments)))}
            <table class="data">
                <thead>
                    <tr>
                        <th>Target</th><th style="width: 40%">Experiments</th><th>n</th><th>
                            Pass rate
                        </th>
                    </tr>
                </thead>
                <tbody>
                    {#each data.targets as t (t.target)}
                        <tr>
                            <td class="mono">{t.target}</td>
                            <td>
                                <div
                                    class="tbar"
                                    style="width: {(t.experiments / max) * 100}%"
                                ></div>
                            </td>
                            <td class="mono">{t.experiments}</td>
                            <td class="mono">
                                {t.pass_rate === null ? '—' : `${(t.pass_rate * 100).toFixed(0)}%`}
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
    </Panel>
{/if}

<style>
    .kpis {
        grid-template-columns: repeat(5, 1fr);
    }
    .kpis.waiting {
        margin-bottom: var(--space-4);
    }
    @media (max-width: 1200px) {
        .kpis {
            grid-template-columns: repeat(3, 1fr);
        }
    }
    @media (max-width: 800px) {
        .kpis {
            grid-template-columns: repeat(2, 1fr);
        }
    }
    .tbar {
        height: 8px;
        border-radius: var(--radius-xs);
        background: var(--accent-dim);
        min-width: 2px;
    }
</style>
