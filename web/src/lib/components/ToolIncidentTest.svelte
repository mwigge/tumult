<script lang="ts">
    // The test that an incident of a tool leads to, or why there is none and
    // what to do.
    import { suggestionHref } from '#lib/alerts.js';
    import type { AlertTest } from '#lib/types.js';

    let { test }: { test: AlertTest } = $props();
</script>

{#if test.can_make}
    <p data-testid="incident-test">
        Tumult can make a test. It {test.does}. It repeats the symptom, not the cause.
        <a href={suggestionHref(test.suggestion)}>See the suggested test</a>
    </p>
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
    .dim {
        color: var(--text-dim);
    }
</style>
