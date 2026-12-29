<script lang="ts">
    // One incident of an incident tool: how it is, its links, what went wrong
    // with the missing test, and its post-mortem. The post-mortem is text of
    // others: it is shown as it is, with no link and no markup of it.
    import { when } from '#lib/incidents.js';
    import {
        TOOL_OUTLINE_NOTE,
        endText,
        noPostMortem,
        notReadText,
        statusLabel,
    } from '#lib/tool-incidents.js';
    import type { IncidentView, ToolIncident } from '#lib/types.js';
    import { webLink } from '#lib/web-link.js';
    import IncidentCauses from '#lib/components/IncidentCauses.svelte';
    import IncidentLinksPanel from '#lib/components/IncidentLinksPanel.svelte';
    import Panel from '#lib/components/Panel.svelte';

    let {
        incident,
        view,
        canLink,
        onchange,
    }: {
        incident: ToolIncident;
        view: IncidentView;
        canLink: boolean;
        onchange: () => Promise<void>;
    } = $props();

    const link = $derived(webLink(incident.link));
    const notRead = $derived(notReadText(incident));
</script>

{#if view === 'outline'}
    <p class="note" data-testid="outline-note">{TOOL_OUTLINE_NOTE}</p>
{/if}
<div class="grid">
    <div class="grid cols-2">
        <Panel title="The incident" tag="section">
            <dl class="facts" data-testid="tool-incident">
                {#if incident.title}
                    <dt>Title</dt>
                    <dd>{incident.title}</dd>
                {/if}
                <dt>From</dt>
                <dd>{incident.connector}, {incident.tool}</dd>
                <dt>Environment</dt>
                <dd>{incident.environment}</dd>
                <dt>State</dt>
                <dd>
                    {statusLabel(incident.status)}{incident.severity
                        ? `, ${incident.severity}`
                        : ''}
                </dd>
                <dt>Started</dt>
                <dd class="mono">{when(incident.started_at)}</dd>
                <dt>Ended</dt>
                <dd class="mono">{endText(incident)}</dd>
                {#if notRead}
                    <dt>Open or ended</dt>
                    <dd data-testid="not-read">{notRead}</dd>
                {/if}
                {#if link}
                    <dt>Its page</dt>
                    <dd><a href={link} rel="noreferrer noopener" target="_blank">{link}</a></dd>
                {/if}
            </dl>
        </Panel>
        <IncidentLinksPanel
            lei={incident.lei}
            reference={incident.reference}
            links={incident.links}
            first="service"
            {canLink}
            {onchange}
        />
    </div>
    <IncidentCauses
        lei={incident.lei}
        reference={incident.reference}
        links={incident.links}
        canChange={canLink}
        ofATool={incident}
    />
    {#if view === 'full'}
        <Panel title="Post-mortem" tag="section">
            {#if incident.post_mortem}
                <p class="dim">
                    Text from {incident.tool}. Tumult took out the people that the tool names, and
                    e-mail addresses.
                </p>
                <pre data-testid="post-mortem">{incident.post_mortem}</pre>
            {:else}
                <p class="dim">{noPostMortem(incident)}</p>
            {/if}
        </Panel>
    {/if}
</div>

<style>
    .note {
        margin: 0 0 var(--space-4);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    .facts {
        display: grid;
        grid-template-columns: max-content minmax(0, 1fr);
        gap: var(--space-1) var(--space-4);
        margin: 0;
        font-size: var(--font-size-xs);
    }
    .facts dt,
    .dim {
        color: var(--text-dim);
    }
    .facts dd {
        margin: 0;
        overflow-wrap: anywhere;
    }
    .dim {
        margin: 0;
        font-size: var(--font-size-xs);
    }
    pre {
        margin: var(--space-3) 0 0;
        white-space: pre-wrap;
        overflow-wrap: anywhere;
        font-size: var(--font-size-xs);
    }
</style>
