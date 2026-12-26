<script lang="ts">
    // Why a run did not pass: the steps that failed, each with its reason,
    // and what to do next.
    import type { RunWhy } from '#lib/run-why.js';
    import State from './State.svelte';

    let { why, experimentId }: { why: RunWhy; experimentId: string } = $props();
</script>

<State kind="error" panel style="margin-bottom: var(--space-4)" data-testid="run-why">
    <b>{why.why}</b>
    {#if why.steps.length > 0}
        <ul>
            {#each why.steps as line, i (i)}
                <li>{line}</li>
            {/each}
        </ul>
    {/if}
    {#if why.more > 0}<p>and {why.more} more</p>{/if}
    <p>
        {why.next}
        <a href="/experiments/{experimentId}">see each step of the run</a>
    </p>
</State>

<style>
    ul {
        /* The panel centres its text; the marks stay with their lines. */
        display: inline-block;
        text-align: left;
        margin: var(--space-2) 0 0;
        padding-left: var(--space-4);
        overflow-wrap: anywhere;
    }
    p {
        margin: var(--space-2) 0 0;
    }
</style>
