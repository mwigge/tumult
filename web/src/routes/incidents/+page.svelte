<script lang="ts">
    // Incidents: the major ICT-related incidents a legal entity imported,
    // each with its stage, when it occurred, whether a linked test closed
    // it, how many of its reports were late, and its links. The feed line
    // says what the DORA score reads. `?lei=` picks the legal entity; with
    // none, the API answers for the first one of the register. The incidents
    // of the connected incident tools stand before them.
    import { page } from '$app/state';
    import { CONNECT_GUIDE_URL } from '#lib/alerts.js';
    import { api } from '#lib/api.js';
    import {
        INCIDENTS_GUIDE_URL,
        OUTLINE_NOTE,
        emptyText,
        feedText,
        incidentHref,
        loopLabel,
        occurred,
        stageLabel,
        when,
    } from '#lib/incidents.js';
    import type { IncidentList } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import IncidentLinks from '#lib/components/IncidentLinks.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import ToolIncidents from '#lib/components/ToolIncidents.svelte';

    const lei = $derived(page.url.searchParams.get('lei') ?? '');

    let list = $state<IncidentList | null>(null);
    let error = $state<string | null>(null);

    $effect(() => {
        const asked = lei;
        let cancelled = false;
        list = null;
        error = null;
        api.incidents(asked)
            .then((answer) => !cancelled && (list = answer))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });
</script>

<PageHeader
    title="Incidents"
    sub="The incidents of your tools and of a legal entity, and the tests that they lead to"
/>

{#if error}
    <State kind="error" panel>Failed to load the incidents: {error}</State>
{:else if !list}
    <State kind="loading" height={240} />
{:else}
    {#if list.from_tools.incidents.length > 0}
        <ToolIncidents {...list.from_tools} view={list.view} />
    {:else}
        <p class="note" data-testid="connect-note">
            Tumult can read the incidents of PagerDuty or incident.io.
            <a href={CONNECT_GUIDE_URL}>Connect your tool</a>
        </p>
    {/if}
    <dl class="facts">
        <dt>Legal entity</dt>
        <dd class="mono">{list.lei ?? 'none in the register'}</dd>
        <dt>Incident feed</dt>
        <dd data-testid="incident-feed">
            <Badge kind="switch" value={list.feed?.connected ? 'connected' : 'not connected'} />
            <span class="dim">{feedText(list.feed)}</span>
        </dd>
    </dl>
    {#if list.view === 'outline'}
        <p class="note" data-testid="outline-note">{OUTLINE_NOTE}</p>
    {/if}
    {#if list.incidents.length === 0}
        <State
            kind="empty"
            panel
            action={{ href: INCIDENTS_GUIDE_URL, label: 'How to import incidents' }}
        >
            {emptyText(list.feed)}
        </State>
    {:else}
        {const entity = $derived(list.lei ?? '')}
        <Panel title="Reported by the legal entity" tag="section" scroll>
            <table class="data">
                <thead>
                    <tr>
                        <th>Reference</th>
                        <th>Stage</th>
                        <th>Occurred</th>
                        <th>Last report sent</th>
                        <th>Loop</th>
                        <th>Late reports</th>
                        <th>Links</th>
                    </tr>
                </thead>
                <tbody>
                    {#each list.incidents as incident (incident.reference)}
                        {const at = $derived(occurred(incident))}
                        <tr>
                            <td>
                                <a class="mono" href={incidentHref(entity, incident.reference)}>
                                    {incident.reference}
                                </a>
                                {#if !incident.major}<Badge tone="neutral" label="non-major" />{/if}
                            </td>
                            <td class="one-line">{stageLabel(incident.stage)}</td>
                            <td class="mono one-line">{at ? when(at) : '—'}</td>
                            <td class="mono one-line">{when(incident.submitted_at)}</td>
                            <td><Badge kind="loop" value={loopLabel(incident.state)} /></td>
                            <td class="mono">{incident.state?.late.length ?? '—'}</td>
                            <td><IncidentLinks links={incident.links} lei={entity} /></td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </Panel>
    {/if}
{/if}

<style>
    .one-line {
        white-space: nowrap;
    }
    .facts {
        display: grid;
        grid-template-columns: max-content 1fr;
        gap: var(--space-1) var(--space-4);
        margin: 0 0 var(--space-4);
        font-size: var(--font-size-xs);
    }
    .facts dt {
        color: var(--text-dim);
    }
    .facts dd {
        margin: 0;
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-1) var(--space-3);
        align-items: baseline;
    }
    .note {
        margin: 0 0 var(--space-4);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
</style>
