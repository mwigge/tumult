<script lang="ts">
    // The state of one place a service is seen from: its sign, its word and
    // when it is from.
    import { fmtAgo, fmtTs } from '#lib/api.js';
    import { PLACE_STATES } from '#lib/layer.js';
    import { seenAt } from '#lib/layer-table.js';
    import type { LayerPlace } from '#lib/types.js';
    import StateMark from './StateMark.svelte';

    let { place }: { place: LayerPlace } = $props();

    const at = $derived(seenAt(place));
</script>

<StateMark look={PLACE_STATES[place.state]} />
{#if at}
    <span class="when" title={fmtTs(at)}>{fmtAgo(at)}</span>
{/if}

<style>
    .when {
        display: block;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        white-space: nowrap;
    }
</style>
