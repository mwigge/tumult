<script lang="ts">
    // The links of an incident as chips: the kind, then the target. A
    // function opens the DORA page, a service and a test their runs on the
    // Experiments page. A workload has no page, so its chip is no link.
    import { linkHref } from '#lib/incidents.js';
    import type { IncidentLink } from '#lib/types.js';

    let { links, lei }: { links: IncidentLink[]; lei: string } = $props();
</script>

<span class="links">
    {#each links as link (`${link.kind}=${link.target}`)}
        {@const href = linkHref(link, lei)}
        {#if href}
            <a class="chip" {href}><span class="kind">{link.kind}</span> {link.target}</a>
        {:else}
            <span class="chip plain"><span class="kind">{link.kind}</span> {link.target}</span>
        {/if}
    {:else}
        <span class="dim">none</span>
    {/each}
</span>

<style>
    .links {
        display: inline-flex;
        flex-wrap: wrap;
        gap: var(--space-1);
    }
    .chip {
        text-decoration: none;
    }
    .plain {
        cursor: default;
    }
    .kind {
        color: var(--text-dim);
    }
</style>
