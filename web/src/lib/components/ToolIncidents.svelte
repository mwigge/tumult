<script lang="ts">
    // The incidents of the connected incident tools, the newest first, each
    // with the test it leads to. They are no reports to an authority, so they
    // stand apart from those of a legal entity.
    import { suggestionHref } from '#lib/alerts.js';
    import { incidentHref, when } from '#lib/incidents.js';
    import { TOOL_OUTLINE_NOTE, lasted, servicesOf, statusLabel } from '#lib/tool-incidents.js';
    import type { IncidentView, ToolIncident } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import Panel from '#lib/components/Panel.svelte';

    let {
        incidents,
        truncated,
        view,
    }: { incidents: ToolIncident[]; truncated: boolean; view: IncidentView } = $props();
</script>

<Panel
    title="From your tools"
    tag="section"
    scroll
    style="margin-bottom: var(--space-4)"
    data-testid="tool-incidents"
>
    <table class="data">
        <thead>
            <tr>
                <th>Incident</th>
                <th>State</th>
                <th>Service</th>
                <th>Started</th>
                <th>Lasted</th>
                <th>From</th>
                <th>Test</th>
            </tr>
        </thead>
        <tbody>
            {#each incidents as incident (`${incident.lei} ${incident.reference}`)}
                <tr>
                    <td class="text">
                        <a class="mono" href={incidentHref(incident.lei, incident.reference)}>
                            {incident.reference}
                        </a>
                        {incident.title ?? ''}
                    </td>
                    <td>
                        <Badge
                            kind="toolincident"
                            value={incident.status}
                            label={statusLabel(incident.status)}
                        />
                        {incident.severity ?? ''}
                    </td>
                    <td class="text">
                        {servicesOf(incident).join(', ') || 'not named'}
                        <span class="dim">in {incident.environment}</span>
                    </td>
                    <td class="mono one-line">{when(incident.started_at)}</td>
                    <td class="mono">{lasted(incident)}</td>
                    <td class="text">
                        {incident.connector} <span class="dim">{incident.tool}</span>
                    </td>
                    <td>
                        {#if incident.test.can_make}
                            <a href={suggestionHref(incident.test.suggestion)}>suggested test</a>
                        {:else}
                            <a href={incidentHref(incident.lei, incident.reference)}>
                                {incident.test.put_away ? 'put away' : 'none, see why'}
                            </a>
                        {/if}
                    </td>
                </tr>
            {/each}
        </tbody>
    </table>
    {#if truncated}
        <p class="dim">These are the {incidents.length} newest. The tool has the others.</p>
    {/if}
    {#if view === 'outline'}
        <p class="dim">{TOOL_OUTLINE_NOTE}</p>
    {/if}
</Panel>

<style>
    .one-line {
        white-space: nowrap;
    }
    .text {
        overflow-wrap: anywhere;
        min-width: 0;
    }
    .dim {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    p {
        margin: var(--space-2) 0 0;
    }
</style>
