<script lang="ts">
    // One incident: whether a linked test closed it, its links, each report
    // as it was sent with how late the late ones were, and its dates. An
    // Operator also reads the text of the reports and the records of
    // activities, and adds and removes links; a Viewer is told what it does
    // not see.
    import { page } from '$app/state';
    import { api } from '#lib/api.js';
    import {
        OUTLINE_NOTE,
        datesOf,
        fieldRows,
        lateLines,
        loopLabel,
        loopText,
        mayLink,
        sentText,
        stageLabel,
        testedBeforeText,
        when,
    } from '#lib/incidents.js';
    import { statusLabel } from '#lib/tool-incidents.js';
    import type { IncidentDetail, MeResponse } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import IncidentCauses from '#lib/components/IncidentCauses.svelte';
    import IncidentLinksPanel from '#lib/components/IncidentLinksPanel.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import ToolIncidentView from '#lib/components/ToolIncidentView.svelte';

    const lei = $derived(page.params.lei ?? '');
    const reference = $derived(page.params.ref ?? '');

    let detail = $state<IncidentDetail | null>(null);
    let error = $state<string | null>(null);
    let me = $state<MeResponse | null>(null);

    $effect(() => {
        api.me()
            .then((answer) => (me = answer))
            .catch(() => (me = null));
    });

    $effect(() => {
        const [at, of] = [lei, reference];
        let cancelled = false;
        detail = null;
        error = null;
        api.incident(at, of)
            .then((answer) => !cancelled && (detail = answer))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    /** Read the incident again after a change of its links. */
    async function reload() {
        detail = await api.incident(lei, reference);
    }

    const incident = $derived(detail?.incident ?? null);
    const ofATool = $derived(detail?.tool_incident ?? null);
    const reports = $derived(
        incident ? `${incident.versions} report${incident.versions === 1 ? '' : 's'}` : '',
    );
    const canLink = $derived(mayLink(me));
</script>

<PageHeader
    title={reference}
    mono
    back={{ href: `/incidents?lei=${encodeURIComponent(lei)}`, label: 'incidents' }}
    sub={incident
        ? `${stageLabel(incident.stage)} · ${reports}`
        : ofATool
          ? `${ofATool.tool}, ${statusLabel(ofATool.status)}`
          : undefined}
>
    {#if incident}
        <Badge kind="loop" value={loopLabel(incident.state)} data-testid="incident-loop" />
        {#if !incident.major}<Badge tone="neutral" label="non-major" />{/if}
    {/if}
</PageHeader>

{#if error}
    <State kind="error" panel>Failed to load the incident: {error}</State>
{:else if detail && ofATool}
    <ToolIncidentView incident={ofATool} view={detail.view} {canLink} onchange={reload} />
{:else if !detail || !incident}
    <State kind="loading" height={240} />
{:else}
    {#if detail.view === 'outline'}
        <p class="note" data-testid="outline-note">{OUTLINE_NOTE}</p>
    {/if}
    <div class="grid">
        <div class="grid cols-2">
            <Panel title="Loop" tag="section">
                <p class="line" data-testid="loop-text">
                    {loopText(incident)}
                    {#if incident.state}{testedBeforeText(incident.state)}{/if}
                </p>
            </Panel>
            <IncidentLinksPanel
                {lei}
                {reference}
                links={incident.links}
                {canLink}
                onchange={reload}
            />
        </div>
        <IncidentCauses {lei} {reference} links={incident.links} canChange={canLink} />
        <Panel title="Reports" tag="section" scroll data-testid="incident-reports">
            <table class="data">
                <thead>
                    <tr>
                        <th>Report</th>
                        <th>Sent</th>
                        <th>Imported</th>
                        <th>Authority reference</th>
                    </tr>
                </thead>
                <tbody>
                    {#each incident.history as version (version.content_sha256 + version.import_id)}
                        <tr>
                            <td>{stageLabel(version.stage)}</td>
                            <td class="mono">{sentText(version)}</td>
                            <td class="mono">{when(version.recorded_at)}</td>
                            <td class="mono">{version.authority_reference ?? '—'}</td>
                        </tr>
                    {/each}
                </tbody>
            </table>
            <ul class="late" data-testid="late-reports">
                {#each lateLines(incident.state) as line (line)}
                    <li>{line}</li>
                {:else}
                    <li class="dim">No report was late.</li>
                {/each}
            </ul>
        </Panel>
        <Panel title="Dates" tag="section">
            <dl class="facts" data-testid="incident-dates">
                {#each datesOf(incident) as date (date.id)}
                    <dt>{date.label} <span class="mono">{date.id}</span></dt>
                    <dd class="mono">{when(date.at)}</dd>
                {:else}
                    <dt>None</dt>
                    <dd>the reports give no date</dd>
                {/each}
            </dl>
        </Panel>
        {#if incident.fields}
            <Panel title="What the reports say" tag="section">
                <dl class="facts" data-testid="incident-text">
                    {#each fieldRows(incident.fields) as row (row.id)}
                        <dt>{row.label} <span class="mono">{row.id}</span></dt>
                        <dd>{row.value}</dd>
                    {/each}
                </dl>
                {#if incident.records && incident.records.length > 0}
                    <h3>Records of activities</h3>
                    <ul class="records" data-testid="incident-records">
                        {#each incident.records as record, i (i)}
                            <li><span class="mono dim">{when(record.at)}</span> {record.text}</li>
                        {/each}
                    </ul>
                {/if}
            </Panel>
        {/if}
    </div>
{/if}

<style>
    .note {
        margin: 0 0 var(--space-4);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    .line {
        margin: 0;
        font-size: var(--font-size-xs);
    }
    .late,
    .records {
        margin: var(--space-3) 0 0;
        padding-left: var(--space-4);
        font-size: var(--font-size-xs);
    }
    .facts {
        display: grid;
        grid-template-columns: max-content minmax(0, 1fr);
        gap: var(--space-1) var(--space-4);
        margin: 0;
        font-size: var(--font-size-xs);
    }
    .facts dt {
        color: var(--text-dim);
    }
    .facts dd {
        margin: 0;
        overflow-wrap: anywhere;
    }
    h3 {
        margin: var(--space-4) 0 0;
        font-size: var(--font-size-xs);
    }
</style>
