<script lang="ts">
    // How to read the letters that the lens Layers puts under the name of a
    // service on the Star Map.
    import { layerWord, PLACE_STATES } from '#lib/layer.js';
    import LayerLegend from './LayerLegend.svelte';

    let { days }: { days: number } = $props();

    const { gap, stale, not_said: unknown } = PLACE_STATES;
    const GUIDE_URL = 'https://tumult.rs/guides/star-map.html#from-where-a-service-was-seen';
    const words = (['black', 'grey', 'white'] as const).map(layerWord);
</script>

<div data-testid="starmap-layer-key">
    <p>
        The letters under a name say from where the service was seen in the last {days} days, whatever
        range the map shows:
        {#each words as word, i (word)}{i > 0 ? ', ' : ''}<b>{word[0]}</b>
            {word.toLowerCase()}{/each}. A node that is no service has no letters.
        <a href={GUIDE_URL}>How to read them</a>
    </p>
    <ul aria-label="What the letters mean">
        <li><b>O</b>: a check read it, or the service sends it.</li>
        <li><b>O{gap.sign}</b>: {gap.word}, something to do. Open the node to see what.</li>
        <li><b>O{stale.sign}</b>: {stale.word}, the last check is older than {days} days.</li>
        <li>
            <b>O{unknown.sign}</b>: not said, or not recorded until the test runs again. It is no
            gap.
        </li>
        <li>
            No letter, or <b>{PLACE_STATES.none.sign}</b> alone: none, and that is often fine.
        </li>
    </ul>
    <LayerLegend />
</div>

<style>
    div {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    p {
        margin: var(--space-3) 0 0;
    }
    ul {
        list-style: none;
        margin: var(--space-2) 0 0;
        padding: 0;
        display: grid;
        gap: var(--space-1);
    }
</style>
