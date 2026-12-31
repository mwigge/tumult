<script lang="ts">
    // One line on the Overview when a service is not as usual or will reach a
    // limit, with a link to the page that says more. Nothing when all is as
    // usual.
    import { api } from '#lib/api.js';
    import { attentionModel, attentionText } from '#lib/odd.js';
    import type { OddBehaviour } from '#lib/types.js';
    import SourceBadge from './SourceBadge.svelte';

    let answer = $state<OddBehaviour | null>(null);
    const text = $derived(answer ? attentionText(answer) : null);
    const model = $derived(answer ? attentionModel(answer) : null);
    let error = $state<string | null>(null);

    $effect(() => {
        api.oddBehaviour()
            .then((found) => (answer = found))
            .catch((e: unknown) => (error = e instanceof Error ? e.message : String(e)));
    });
</script>

{#if error}
    <p class="attention" role="alert">Failed to look for odd behaviour: {error}</p>
{:else if text}
    <p class="attention" data-testid="attention">
        <span aria-hidden="true">!</span>
        {#if model}<SourceBadge {model} />{/if}
        {text}
        <a href="/metrics">See Metrics</a>
    </p>
{/if}

<style>
    .attention {
        margin: 0 0 var(--space-4);
        padding: var(--space-2) var(--space-3);
        border: var(--border-width-sm) solid var(--border-strong);
        border-radius: var(--radius-xs);
        font-size: var(--font-size-sm);
        overflow-wrap: anywhere;
    }
    .attention > span[aria-hidden] {
        margin-right: var(--space-1);
        font-weight: var(--font-weight-bold);
    }
</style>
