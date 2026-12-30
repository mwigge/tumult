<script lang="ts">
    // Impact panel for a finished run: first what the guard measured and what
    // the checks saw, then the values each check read, then each check over
    // time. Its usual range is drawn only where there are enough readings to
    // know one; the provenance line names the model that made it. A run
    // without probe samples (404) shows nothing but a one-line note; any
    // other failure is an error and says so.
    import { onMount } from 'svelte';
    import { ApiError, api } from '#lib/api.js';
    import type { ProbeImpact, RunImpact } from '#lib/types.js';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import type { LegendItem } from '#lib/legend.js';
    import {
        guardLook,
        guardText,
        recoveryText,
        shadeOf,
        valueText,
        worstText,
    } from '#lib/run-impact.js';
    import ChartLegend from './ChartLegend.svelte';
    import FanChart from './FanChart.svelte';
    import Panel from './Panel.svelte';
    import State from './State.svelte';
    import StateMark from './StateMark.svelte';

    let { runId }: { runId: string } = $props();

    let impact = $state<RunImpact | null>(null);
    // 404: the run has nothing to compare. Not an error.
    let empty = $state(false);
    let failure = $state<string | null>(null);

    function failed(e: unknown): void {
        if (e instanceof ApiError && e.status === 404) {
            empty = true;
            return;
        }
        failure = e instanceof Error ? e.message : String(e);
    }

    $effect(() => {
        const id = runId;
        let cancelled = false;
        impact = null;
        empty = false;
        failure = null;
        api.runImpact(id)
            .then((r) => {
                if (!cancelled) impact = r;
            })
            .catch((e: unknown) => {
                if (!cancelled) failed(e);
            });
        return () => {
            cancelled = true;
        };
    });

    // The daemon reports why it fell back as a code; unknown codes are
    // shown as they are.
    const FALLBACKS: Record<string, string> = {
        unreachable: 'sidecar unreachable',
        timeout: 'sidecar timed out',
        bad_response: 'sidecar answer not usable',
        rejected: 'sidecar refused the request',
        busy: 'sidecar busy',
        circuit_open: 'sidecar circuit open',
    };

    function fallback(code: string): string {
        return FALLBACKS[code] ?? code;
    }

    /** Whether a range was made to compare the readings with. */
    const hasRange = (p: ProbeImpact) => p.comparison === 'usable' || p.comparison === 'flat';

    const pct = (v: number | null | undefined) => (v == null ? '–' : `${Math.round(v * 100)} %`);

    /** When the readings of one check were back in their usual range. */
    function backInRange(p: ProbeImpact): string {
        const time = p.recovery?.recovery_time_s;
        if (time != null) return `back in the usual range ${time.toFixed(1)} s after the last step`;
        return p.recovery?.status === 'unrecovered'
            ? 'not back in the usual range while the run watched'
            : 'too few readings after the last step to tell when it was back in the usual range';
    }

    /** The failed reads of a check, or none for a number of the load. */
    const failedText = (checks: ProbeImpact['checks']) =>
        checks ? `${checks.failed} of ${checks.total}` : '–';

    // The chart is drawn in the colours of the theme in force, and so is its legend.
    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const legend = $derived.by(() => {
        const t = chartTokens(theme);
        return (shade: string, range: boolean): LegendItem[] => [
            { label: 'what the check read', color: t.text, mark: 'line' },
            { label: shade, color: t.warn },
            ...(range
                ? [
                      { label: 'the usual value', color: t.accent, mark: 'dashed' as const },
                      { label: 'the usual range', color: t.accent },
                  ]
                : []),
        ];
    });

    function marks(p: ProbeImpact): { at: number; label: string }[] {
        const out: { at: number; label: string }[] = [];
        if (p.values.highest_ts_ms !== null) {
            out.push({ at: p.values.highest_ts_ms, label: 'highest' });
        }
        if (p.comparison === 'usable' && p.recovery?.recovered_at_ms != null) {
            out.push({ at: p.recovery.recovered_at_ms, label: 'back in range' });
        }
        return out;
    }

    function referenceLabel(p: ProbeImpact): string {
        return p.reference === 'post_backcast'
            ? 'the usual range is made from the readings after the last step'
            : 'the usual range is made from the readings before the first step';
    }
</script>

<Panel title="Impact" style="margin-bottom: var(--space-4)" data-testid="impact">
    {#if failure}
        <State kind="error" data-testid="impact-error">
            The impact could not be loaded: {failure}
        </State>
    {:else if empty}
        <State kind="empty">No probe samples to compare for this run.</State>
    {:else if !impact}
        <State kind="loading" height={200} role="status" aria-label="Loading the impact" />
    {:else}
        <div data-testid="impact-summary">
            {#each impact.planned_outages as outage (outage.guard)}
                <p class="lead" data-testid="impact-guard">
                    <StateMark look={guardLook(outage)} />
                    {guardText(outage)}
                    <span class="dim">
                        from the start of the fault, measured by the guard {outage.guard}
                    </span>
                </p>
            {/each}
            <p class="lead" data-testid="impact-recovery">{recoveryText(impact)}</p>
        </div>
        <div class="table-frame ruled">
            <table class="data" aria-label="What each check read before and since the fault">
                <thead>
                    <tr>
                        <th scope="col">Check</th>
                        <th scope="col" class="num">Before the fault</th>
                        <th scope="col" class="num">Highest since</th>
                        <th scope="col" class="num">Last</th>
                        <th scope="col" class="num">Reads that failed</th>
                    </tr>
                </thead>
                <tbody>
                    {#each impact.probes as { probe, values, checks } (probe)}
                        <tr>
                            <th scope="row">{probe}</th>
                            <td class="num">{valueText(values.before, values.unit)}</td>
                            <td class="num">{worstText(values)}</td>
                            <td class="num">{valueText(values.last, values.unit)}</td>
                            <td class="num">{failedText(checks)}</td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
        <p class="dim">A value in ms or s is how long the check took to answer.</p>
        {#each impact.probes as p, i (p.probe)}
            <div class="probe">
                <h3>{p.probe}</h3>
                {#if p.error || !p.series || !p.fault}
                    <State kind="empty">{p.error ?? 'no comparable samples'}</State>
                {:else}
                    {const shade = $derived(shadeOf(impact, p.fault))}
                    <FanChart
                        id="impact-{i}"
                        series={p.series}
                        name={p.probe}
                        unit={p.values.unit}
                        label="{p.probe}: what the check read, and its usual range where there is one"
                        windows={shade.windows}
                        marks={marks(p)}
                    />
                    <ChartLegend id="impact-{i}" items={legend(shade.label, hasRange(p))} />
                    <div class="facts" data-testid="impact-probe-{p.probe}">
                        {#if p.comparison === 'usable'}
                            <span>
                                {pct(p.impact?.during_outside_ratio)} of the readings while the steps
                                ran were outside the usual range
                            </span>
                            <span>{backInRange(p)}</span>
                            <span>{referenceLabel(p)}</span>
                        {:else}
                            <span data-testid="impact-no-range">
                                No usual range: {p.comparison_reason}.
                            </span>
                        {/if}
                    </div>
                {/if}
            </div>
        {/each}
        {#if impact.provenance && impact.probes.some(hasRange)}
            <p class="prov" data-testid="impact-provenance">
                model {impact.provenance.model}
                {impact.provenance.version} · weights {impact.provenance.weights_hash}
                {#if impact.provenance.fallback_reason}
                    <span data-testid="impact-fallback">
                        · fallback: {fallback(impact.provenance.fallback_reason)}
                    </span>
                {/if}
            </p>
        {/if}
    {/if}
</Panel>

<style>
    .lead {
        margin: 0 0 var(--space-3);
    }
    td {
        white-space: nowrap;
    }
    .dim,
    .facts,
    .prov {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .facts {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2) var(--space-5);
    }
    .prov {
        font-family: var(--mono, monospace);
    }
    .probe {
        margin-top: var(--space-4);
    }
    .probe h3 {
        font-size: var(--font-size-md);
        margin: 0 0 var(--space-1);
        overflow-wrap: anywhere;
    }
</style>
