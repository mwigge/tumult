<script lang="ts">
    // The test that an incident of a tool leads to, or why there is none and
    // what to do.
    import { testHref } from '#lib/drafts.js';
    import type { AlertTest } from '#lib/types.js';

    let { test }: { test: AlertTest } = $props();
</script>

{#if test.can_make}
    <p data-testid="incident-test">
        <b>{test.summary.does}</b>. {test.summary.passes}
    </p>
    <p><a class="btn primary" href={testHref(test.candidate)}>See the test</a></p>
{:else}
    <p data-testid="no-test">
        {test.why_not}
        {#if test.put_away}
            {test.put_away.actor}: {test.put_away.reason}
        {/if}
    </p>
    <p class="dim">What to do: {test.what_to_do}</p>
{/if}

<style>
    p {
        margin: 0 0 var(--space-1);
        font-size: var(--font-size-xs);
        overflow-wrap: anywhere;
    }
    a.btn {
        display: inline-block;
    }
    .dim {
        color: var(--text-dim);
    }
</style>
