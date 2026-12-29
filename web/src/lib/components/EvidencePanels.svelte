<script lang="ts">
    // The evidence of one run, as its journal in the lake says it: the
    // steady state, the objectives, the steps, the load and the samples
    // of the probes. The charts are the ones of the report `tumult report`
    // writes. A run the lake has no journal of has no evidence.
    import { onMount } from 'svelte';
    import { fmtDuration } from '#lib/api.js';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import type { ChartTheme } from '#lib/echarts.js';
    import {
        fmtMargin,
        fmtValue,
        loadFacts,
        loadLatencyOption,
        loadThroughputOption,
        objectiveTarget,
        phaseLabel,
        probeSamplesOption,
        recoveryRows,
        samplesNote,
        steadyState,
        stepOffset,
    } from '#lib/evidence.js';
    import { rtsFacts, rtsLimbRows, rtsVerdict, showsBand, sloRows } from '#lib/slo-budget.js';
    import type { RunEvidence } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import EChart from './EChart.svelte';
    import Panel from './Panel.svelte';
    import State from './State.svelte';

    let { evidence }: { evidence: RunEvidence | null } = $props();

    let theme = $state<ChartTheme>(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const tokens = $derived(chartTokens(theme));
</script>

{#if evidence === null}
    <State kind="empty" panel style="margin-bottom: var(--space-4)" data-testid="no-evidence">
        The lake has no journal of this run, so this page has no steps, objectives, load or probe
        samples to show.
    </State>
{:else}
    {const before = $derived(evidence.hypothesis.before_met)}
    {const after = $derived(evidence.hypothesis.after_met)}
    {const recovery = $derived(recoveryRows(evidence.recovery, evidence.objectives))}
    {const note = $derived(samplesNote(evidence))}
    <div class="grid cols-2 block">
        <Panel title="Steady state" data-testid="evidence-steady" scroll>
            <dl class="facts">
                <div>
                    <dt>Kind of test</dt>
                    <dd>
                        <Badge tone="neutral" data-testid="run-kind" label={evidence.kind} />
                    </dd>
                </div>
                {#if before !== null || after !== null}
                    {const first = $derived(steadyState(before))}
                    {const last = $derived(steadyState(after))}
                    <div>
                        <dt>Before the method</dt>
                        <dd>
                            <Badge kind="verdict" value={first} data-testid="steady-before" />
                        </dd>
                    </div>
                    <div>
                        <dt>After the method</dt>
                        <dd>
                            <Badge kind="verdict" value={last} data-testid="steady-after" />
                        </dd>
                    </div>
                {/if}
            </dl>
            {#if before === null && after === null}
                <State kind="empty">This run checked no steady state.</State>
            {/if}
            {#if recovery.length > 0}
                <table class="data" aria-label="Recovery">
                    <thead>
                        <tr><th>Recovery</th><th>Target</th><th>Measured</th></tr>
                    </thead>
                    <tbody>
                        {#each recovery as row (row.label)}
                            <tr>
                                <td>{row.label}</td>
                                <td class="mono">{row.target}</td>
                                <td class="mono">{row.measured}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </Panel>

        <Panel
            title={`Objectives (${evidence.objectives.length})`}
            data-testid="evidence-objectives"
            scroll
        >
            {#if evidence.objectives.length === 0}
                <State kind="empty">This run had no objective.</State>
            {:else}
                <table class="data">
                    <thead>
                        <tr>
                            <th>Objective</th><th>Metric</th><th>Target</th><th>Observed</th>
                            <th>Margin</th><th>Verdict</th><th>Criticality</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each evidence.objectives as objective, i (i)}
                            <tr>
                                <td class="mono">{objective.nfr_id}</td>
                                <td class="mono">{objective.metric}</td>
                                <td class="mono">{objectiveTarget(objective)}</td>
                                <td class="mono">{fmtValue(objective.observed)}</td>
                                <td class="mono">{fmtMargin(objective.margin)}</td>
                                <td>
                                    <Badge kind="verdict" value={objective.state} />
                                </td>
                                <td>{objective.criticality}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </Panel>
    </div>

    {const slos = $derived(sloRows(evidence))}
    {#if slos.length > 0}
        {const band = $derived(showsBand(slos))}
        <div class="panel block" data-testid="evidence-slos" data-scroll>
            <h2>SLO budget ({slos.length})</h2>
            <p class="note lead">
                What this run cost each SLO its objectives name. A run is shorter than the window of
                an SLO, so it shows the cost, not whether the SLO is met.
                {#if band}The band at start is the test advice of the SLO when the run started.{/if}
            </p>
            <table class="data" aria-label="SLO budget">
                <thead>
                    <tr>
                        <th>SLO</th><th>Objectives</th><th>Bad events</th><th>Budget burned</th>
                        <th>Downtime seen</th>
                        {#if band}<th>Band at start</th>{/if}
                    </tr>
                </thead>
                <tbody>
                    {#each slos as row (row.slo)}
                        <tr>
                            <td class="mono">{row.slo}</td>
                            <td class="mono">{row.objectives}</td>
                            <td class="mono">{row.bad}</td>
                            <td class="mono">{row.budget}</td>
                            <td class="mono">{row.downtime}</td>
                            {#if band}
                                <td>
                                    {#if row.band}
                                        <Badge kind="advice" value={row.band} />
                                    {:else}
                                        —
                                    {/if}
                                </td>
                            {/if}
                        </tr>
                    {/each}
                </tbody>
            </table>
            {#each evidence.slos ?? [] as slo (slo.slo_id)}
                {#if slo.rts}
                    <section class="rts" data-testid="rts-reading">
                        <h3>RTS 2024/1772: <span class="mono">{slo.slo_id}</span></h3>
                        <p data-testid="rts-verdict">{rtsVerdict(slo.rts)}</p>
                        <dl class="facts small">
                            {#each rtsFacts(slo.rts) as [name, value] (name)}
                                <div>
                                    <dt>{name}</dt>
                                    <dd class="mono">{value}</dd>
                                </div>
                            {/each}
                        </dl>
                        <table class="data" aria-label={`Limbs of RTS 2024/1772 for ${slo.slo_id}`}>
                            <thead>
                                <tr>
                                    <th>Limb</th><th>Limit</th><th>Holds</th><th>
                                        Time left to act
                                    </th>
                                    <th>Met</th>
                                </tr>
                            </thead>
                            <tbody>
                                {#each rtsLimbRows(slo.rts) as limb (limb.limb)}
                                    <tr>
                                        <td>{limb.limb}</td>
                                        <td class="mono">{limb.limit}</td>
                                        <td>{limb.holds}</td>
                                        <td class="mono">{limb.left}</td>
                                        <td><Badge kind="limb" value={limb.met} /></td>
                                    </tr>
                                {/each}
                            </tbody>
                        </table>
                    </section>
                {/if}
            {/each}
        </div>
    {/if}

    <div class="panel block" data-testid="evidence-steps" data-scroll>
        <h2>Steps ({evidence.steps.length})</h2>
        {#if evidence.steps.length === 0}
            <State kind="empty">This run took no step.</State>
        {:else}
            <table class="data">
                <thead>
                    <tr>
                        <th>Phase</th><th>Step</th><th>Type</th><th>Status</th><th>Started</th>
                        <th>Took</th><th>Result</th>
                    </tr>
                </thead>
                <tbody>
                    {#each evidence.steps as step, i (i)}
                        {const result = $derived(step.error ?? step.output ?? '')}
                        <tr>
                            <td>{phaseLabel(step.phase)}</td>
                            <td class="mono">{step.name}</td>
                            <td>{step.activity_type}</td>
                            <td><Badge kind="step" value={step.status} /></td>
                            <td class="mono">{stepOffset(evidence, step.started_at_ns)}</td>
                            <td class="mono">{fmtDuration(step.duration_ms * 1_000_000)}</td>
                            <td class="mono result" title={result}>{result}</td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
    </div>

    <div class="panel block" data-testid="evidence-load">
        <h2>Load</h2>
        {#if evidence.load === null}
            <State kind="empty">This run had no load.</State>
        {:else}
            {const latency = $derived(loadLatencyOption(evidence, tokens))}
            {const throughput = $derived(loadThroughputOption(evidence, tokens))}
            <dl class="facts">
                {#each loadFacts(evidence.load) as [name, value] (name)}
                    <div>
                        <dt>{name}</dt>
                        <dd class="mono">{value}</dd>
                    </div>
                {/each}
            </dl>
            {#if latency !== null && throughput !== null}
                <div class="grid cols-2">
                    <EChart
                        option={latency}
                        height={240}
                        id="run-load-latency"
                        label="Latency of the load over time: p50, p95 and p99"
                    />
                    <EChart
                        option={throughput}
                        height={240}
                        id="run-load-throughput"
                        label="Throughput and error rate of the load over time"
                    />
                </div>
            {/if}
        {/if}
    </div>

    <div class="panel block" data-testid="evidence-samples">
        <h2>Probe samples ({evidence.probe_samples_total})</h2>
        {#if evidence.probe_samples.length === 0}
            <State kind="empty">This run took no probe samples.</State>
        {:else}
            <EChart
                option={probeSamplesOption(evidence, tokens)}
                height={260}
                id="run-probe-samples"
                label="How long each probe sample took over the time of the run"
            />
            {#if note !== null}
                <p class="note" data-testid="samples-note">{note}</p>
            {/if}
        {/if}
    </div>
{/if}

<style>
    .block {
        margin-bottom: var(--space-4);
    }
    .facts {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-3) var(--space-7);
        margin: 0 0 var(--space-3);
    }
    .facts dt {
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-md);
        margin-bottom: var(--space-1);
    }
    .facts dd {
        margin: 0;
        font-size: var(--font-size-xl);
        font-weight: var(--font-weight-strong);
    }
    .result {
        max-width: 360px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .note {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin: var(--space-2) 0 0;
    }
    .note.lead {
        margin: 0 0 var(--space-3);
    }
    .rts {
        margin-top: var(--space-4);
    }
    .rts h3 {
        font-size: var(--font-size-md);
        margin: 0 0 var(--space-2);
    }
    .rts p {
        margin: 0 0 var(--space-3);
    }
    .facts.small dd {
        font-size: var(--font-size-md);
    }
</style>
