<script lang="ts">
    import { page } from '$app/state';
    import { api, fmtAgo, fmtDuration, fmtTs } from '#lib/api.js';
    import { experimentDurationNs } from '#lib/duration.js';
    import { labReturn } from '#lib/lab-return.js';
    import { toneOf } from '#lib/tone.js';
    import type { ExperimentDetail, Span } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import EvidencePanels from '#lib/components/EvidencePanels.svelte';
    import RunLooksPanel from '#lib/components/RunLooksPanel.svelte';
    import RunAlerts from '#lib/components/RunAlerts.svelte';
    import StatusBadge from '#lib/components/StatusBadge.svelte';
    import Waterfall from '#lib/components/Waterfall.svelte';
    import SpanDrawer from '#lib/components/SpanDrawer.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import MetaRow from '#lib/components/MetaRow.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    const id = $derived(page.params.id ?? '');
    // The learn lab that opened this run, to link back to; null for none.
    const lab = $derived(labReturn(page.url.searchParams.get('lab')));

    let detail: ExperimentDetail | null = $state(null);
    let error: string | null = $state(null);
    let selected: Span | null = $state(null);
    // The experiment once it is shown: null while it loads and after an error.
    const shown = $derived.by(() => (error ? null : (detail?.experiment ?? null)));

    $effect(() => {
        let cancelled = false;
        detail = null;
        error = null;
        api.experiment(id)
            .then((d) => !cancelled && (detail = d))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });
</script>

<PageHeader
    title={shown ? (shown.name ?? shown.id) : 'Experiment'}
    back={{ href: '/experiments', label: 'experiments' }}
>
    {#if shown}
        {const exp = $derived(shown)}
        <StatusBadge status={exp.status} />
        {#if exp.journal_only}
            <Badge
                tone="neutral"
                title="This run sent no trace. The lake holds its journal."
                label="journal only"
            />
        {/if}
        <span class="sub mono">{exp.id}</span>
    {/if}
    {#if lab}
        <a class="btn" href={lab}>Back to the lab</a>
    {/if}
</PageHeader>
{#if error}
    <State kind="error" panel>{error}</State>
{:else if !detail}
    <State kind="loading" height={120} style="margin-bottom: var(--space-4)" />
    <State kind="loading" height={320} />
{:else}
    {const exp = $derived(detail.experiment)}
    {const ranNs = $derived(experimentDurationNs(exp))}

    <MetaRow>
        <Panel variant="meta" title="Started">
            <b>{fmtTs(exp.started_ns)} ({fmtAgo(exp.started_ns)})</b>
        </Panel>
        <div class="panel meta">
            <span>Duration</span><b class="mono">{fmtDuration(ranNs)}</b>
            {#if exp.duration_ns !== null && exp.duration_ns !== ranNs}
                <small title="The trace span also covers the wait that seals the run.">
                    trace span {fmtDuration(exp.duration_ns)}
                </small>
            {/if}
        </div>
        <Panel variant="meta" title="Deviations">
            <b class="mono">{exp.deviations ?? '—'}</b>
        </Panel>
        <Panel variant="meta" title="Target">
            <b class="mono">
                {exp.target_system ?? '—'}{exp.target_technology
                    ? ` · ${exp.target_technology}`
                    : ''}{exp.target_environment ? ` · ${exp.target_environment}` : ''}
            </b>
        </Panel>
    </MetaRow>

    <RunLooksPanel {detail} />

    <RunAlerts run={exp.id} />

    <EvidencePanels evidence={detail.evidence ?? null} />

    <Panel
        title={exp.journal_only
            ? 'Trace waterfall'
            : `Trace waterfall — ${detail.spans.length} span${detail.spans.length === 1 ? '' : 's'}`}
        style="margin-bottom: var(--space-4)"
    >
        {#if exp.journal_only}
            <State kind="empty" data-testid="no-trace">
                This run sent no trace. What you see here comes from its journal.
            </State>
        {:else if detail.spans.length === 0}
            <State kind="empty">No spans recorded for this experiment.</State>
        {:else}
            <Waterfall spans={detail.spans} onselect={(s) => (selected = s)} />
        {/if}
    </Panel>

    <div class="grid cols-2">
        <Panel title={`Logs (${detail.logs.length})`}>
            {#if detail.logs.length === 0}
                <State kind="empty">No logs correlated to this experiment.</State>
            {:else}
                <div class="logs">
                    {#each detail.logs as log, i (i)}
                        <div class="log">
                            <span class="mono ts">{fmtTs(log.ts_ns)}</span>
                            <span class="mono sev {toneOf('severity', log.severity_text)}">
                                {log.severity_text ?? 'LOG'}
                            </span>
                            <span>{log.body}</span>
                        </div>
                    {/each}
                </div>
            {/if}
        </Panel>
        <Panel title={`Metric points (${detail.metrics.length})`} scroll>
            {#if detail.metrics.length === 0}
                <State kind="empty">
                    No metric points with the name of this experiment in the time of this run.
                </State>
            {:else}
                <table class="data">
                    <thead>
                        <tr><th>Time</th><th>Metric</th><th>Value</th><th>Outcome</th></tr>
                    </thead>
                    <tbody>
                        {#each detail.metrics as m, i (i)}
                            <tr>
                                <td class="mono">{fmtTs(m.ts_ns)}</td>
                                <td class="mono">{m.metric_name}</td>
                                <td class="mono">{m.value}</td>
                                <td>{m.outcome_status ?? ''}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </Panel>
    </div>

    {#if selected}
        <SpanDrawer span={selected} logs={detail.logs} onclose={() => (selected = null)} />
    {/if}
{/if}

<style>
    .meta small {
        display: block;
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
        margin-top: var(--space-1);
    }
    .logs {
        max-height: 420px;
        overflow-y: auto;
    }
    .log {
        display: flex;
        gap: var(--space-3);
        padding: var(--space-1) 0;
        font-size: var(--font-size-xs);
        border-bottom: var(--border-width-sm) solid
            color-mix(in srgb, var(--border) 50%, transparent);
    }
    .sev {
        flex: 0 0 44px;
        color: var(--text-dim);
    }
    .sev.warn {
        color: var(--warn);
    }
    .sev.fail {
        color: var(--fail);
    }
</style>
