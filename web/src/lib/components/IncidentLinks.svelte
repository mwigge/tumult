<script lang="ts">
    // The links of an incident as chips: the kind, then the target. A
    // function opens the DORA page, a service and a test their runs on the
    // Experiments page. A workload has no page, so its chip is no link.
    // With `onremove`, each chip has a button that removes its link.
    import { linkHref } from '#lib/incidents.js';
    import type { IncidentLink } from '#lib/types.js';

    let {
        links,
        lei,
        onremove,
        busy = false,
    }: {
        links: IncidentLink[];
        lei: string;
        onremove?: (link: IncidentLink) => void;
        busy?: boolean;
    } = $props();
</script>

{#snippet chip(link: IncidentLink)}
    {const href = $derived(linkHref(link, lei))}
    {#if href}
        <a class="chip" {href}><span class="kind">{link.kind}</span> {link.target}</a>
    {:else}
        <span class="chip plain"><span class="kind">{link.kind}</span> {link.target}</span>
    {/if}
{/snippet}

<span class="links">
    {#each links as link (`${link.kind}=${link.target}`)}
        {#if onremove}
            <span class="removable">
                {@render chip(link)}
                <button
                    type="button"
                    class="remove"
                    aria-label={`Remove the ${link.kind} link ${link.target}`}
                    title="Remove this link"
                    disabled={busy}
                    onclick={() => onremove(link)}
                >
                    ×
                </button>
            </span>
        {:else}
            {@render chip(link)}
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
    .removable {
        display: inline-flex;
        align-items: center;
        min-width: 0;
    }
    /* 24 px each way: the least size of a pointer target (WCAG 2.5.8). */
    .remove {
        min-width: var(--space-6);
        min-height: var(--space-6);
        padding: 0 var(--space-1);
        border: none;
        background: none;
        color: var(--text-dim);
        cursor: pointer;
        font-size: var(--font-size-xs);
    }
    .remove:hover:not(:disabled) {
        color: var(--fail);
    }
</style>
