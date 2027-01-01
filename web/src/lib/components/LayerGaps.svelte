<script lang="ts">
    // The missing layers that ask for something to do: what is missing, what
    // to do, and the page that shows how. The daemon writes the texts.
    import { PLACE_STATES } from '#lib/layer.js';
    import type { LayerGap } from '#lib/types.js';
    import StateMark from './StateMark.svelte';

    let { gaps }: { gaps: LayerGap[] } = $props();
</script>

{#if gaps.length > 0}
    <ul aria-label="What to do about the gaps" data-testid="layer-gaps">
        {#each gaps as gap, i (i)}
            <li>
                <StateMark look={PLACE_STATES.gap} />: {gap.text}
                {gap.what_to_do} <a href={gap.guide}>Show me how</a>
            </li>
        {/each}
    </ul>
{/if}

<style>
    ul {
        list-style: none;
        margin: var(--space-3) 0 0;
        padding: 0;
        display: grid;
        gap: var(--space-2);
        overflow-wrap: anywhere;
    }
</style>
