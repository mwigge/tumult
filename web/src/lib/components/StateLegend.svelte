<script lang="ts">
    // What each state of a table means, one line for each, with the mark
    // that its cells show.
    import type { StateLook } from '#lib/state-look.js';
    import StateMark from './StateMark.svelte';

    let { items }: { items: { look: StateLook; means: string }[] } = $props();
</script>

<ul aria-label="What the signs mean">
    {#each items as { look, means } (look.word)}
        <li><StateMark {look} />: {means}</li>
    {/each}
</ul>

<style>
    ul {
        list-style: none;
        margin: var(--space-3) 0 0;
        padding: 0;
        display: grid;
        gap: var(--space-1);
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
</style>
