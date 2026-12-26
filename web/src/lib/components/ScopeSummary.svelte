<script lang="ts">
    import type { DryRunScope } from '#lib/types.js';
    import { affectsText, targetNames } from '#lib/blast-radius.js';
    import TargetDependants from '#lib/components/TargetDependants.svelte';

    /** `env` is the environment of the run, for what depends on its target. */
    let { scope, env }: { scope: DryRunScope; env?: string } = $props();

    /** One "key: value" target pair for display; non-strings render as JSON. */
    function targetPairs(targets: Record<string, unknown>): string {
        return Object.entries(targets)
            .map(([k, v]) => `${k}: ${typeof v === 'string' ? v : JSON.stringify(v)}`)
            .join(', ');
    }
</script>

<div class="scope">
    {#if scope.blast_radius}
        <div class="note">{scope.blast_radius}</div>
    {/if}
    {#if scope.actions.length === 0}
        <div class="hint">
            {scope.only_measures
                ? 'No fault actions — this definition only measures.'
                : 'No fault actions in the method, but this definition can act: it has a rollback, a control or a load.'}
        </div>
    {:else}
        <ul>
            {#each scope.actions as a, i (i)}
                <li>
                    <span class="mono">{a.step}</span>
                    <span class="meta mono">{a.provider} {a.action}</span>
                    {#if Object.keys(a.targets).length > 0}
                        <span class="targets mono">→ {targetPairs(a.targets)}</span>
                    {/if}
                </li>
            {/each}
        </ul>
        {#if scope.target}
            <div class="hint">
                Declared target: <span class="mono">{scope.target.system}</span>
                {scope.target.environment ? `in ${scope.target.environment}` : ''}
            </div>
        {/if}
        <div class="hint">
            {affectsText(scope)}{scope.max_concurrent_faults !== null
                ? ` At most ${scope.max_concurrent_faults} at once.`
                : ''}
        </div>
        <TargetDependants targets={targetNames(scope)} {env} />
    {/if}
    {#if scope.guards.length > 0}
        <h3>Guards — halt when breached</h3>
        <ul>
            {#each scope.guards as g, i (i)}
                <li>
                    <span class="mono">{g.name}</span>
                    <span class="meta">
                        probe {g.probe} · {g.min_breaches} breach{g.min_breaches === 1
                            ? ''
                            : 'es'}{g.back_within_s
                            ? `, or not back within ${g.back_within_s} s`
                            : ''}
                    </span>
                </li>
            {/each}
        </ul>
    {/if}
</div>

<style>
    .note {
        border-left: var(--border-width-md) solid var(--warn);
        padding: var(--space-1) var(--space-3);
        color: var(--text-dim);
        font-size: var(--font-size-md);
        margin-bottom: var(--space-2);
    }
    .scope ul {
        margin: var(--space-1) 0;
        padding-left: var(--space-6);
    }
    .scope li {
        padding: var(--space-1) 0;
        font-size: var(--font-size-md);
    }
    .scope li .meta {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin-left: var(--space-2);
    }
    .scope li .targets {
        color: var(--warn);
        font-size: var(--font-size-xs);
        margin-left: var(--space-2);
    }
    h3 {
        font-size: var(--font-size-xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-md);
        color: var(--text-dim);
        margin: var(--space-3) 0 var(--space-1);
    }
</style>
