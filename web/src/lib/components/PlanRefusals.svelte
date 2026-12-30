<script lang="ts">
    // What the daemon holds against a plan: each rule in plain words, what
    // to do about it, and the reason as the daemon gives it.
    import { refusalWords } from '#lib/approval.js';
    import type { DryRunRefusal } from '#lib/types.js';

    let {
        refusals,
        title,
    }: {
        refusals: DryRunRefusal[];
        /** What the refusals stop, when it is no run. */
        title?: string;
    } = $props();

    const stops = $derived(refusals.some((refusal) => refusal.stops === 'run'));
</script>

{#if refusals.length > 0}
    <div class="refusals" role="status" data-testid="plan-refusals">
        <b>
            {title ??
                (stops
                    ? 'This run would not start.'
                    : 'You can ask for this run, but no one could approve it as things are now.')}
        </b>
        <ul>
            {#each refusals as refusal, i (i)}
                {const words = $derived(refusalWords(refusal))}
                <li>
                    {words.what}
                    {words.todo}
                    <span class="reason">
                        <span class="mono">{refusal.rule}</span>{#if words.detail}: {words.detail}{/if}
                    </span>
                </li>
            {/each}
        </ul>
    </div>
{/if}

<style>
    .refusals {
        margin: var(--space-3) 0;
        padding: var(--space-3);
        border: var(--border-width-sm) solid color-mix(in srgb, var(--warn) 55%, var(--border));
        border-radius: var(--radius-xl);
        line-height: var(--line-height-body);
    }
    ul {
        margin: var(--space-2) 0 0;
        padding-left: var(--space-4);
    }
    .reason {
        display: block;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        overflow-wrap: anywhere;
    }
</style>
