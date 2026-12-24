<script lang="ts">
    // What a person has to know of a plan that the daemon takes: the steps
    // under an entry of the operator, what a fault of the plan lacks, and a
    // file in a form that a later release will not read.
    import type { PlanWarning } from '#lib/types.js';

    let {
        operatorSteps = [],
        warnings = [],
        ended = false,
        unknown = null,
    }: {
        /** One line for each step, as the daemon says it. */
        operatorSteps?: string[];
        warnings?: PlanWarning[];
        /** The lines are of a run that ended, not of a plan. */
        ended?: boolean;
        /** Why the steps are not known: `plan` when the daemon could not read
            the plan, `run` for a run that keeps no record of them. */
        unknown?: 'plan' | 'run' | null;
    } = $props();

    const steps = $derived(operatorSteps.length === 1 ? '1 step' : `${operatorSteps.length} steps`);
    const are = $derived(operatorSteps.length === 1 ? 'is' : 'are');
    const OLD_FORM = 'definition.old_form';
    const oldForm = $derived(warnings.find((warning) => warning.rule === OLD_FORM));
    const lacks = $derived(warnings.filter((warning) => warning.rule !== OLD_FORM));
</script>

{#if unknown}
    <div class="note" role="status" data-testid="operator-steps-unknown">
        {#if unknown === 'plan'}
            The plan could not be read, so this page does not say which steps the operator allowed.
        {:else}
            This run keeps no record of the steps the operator allowed. It is of an earlier version,
            or the record could not be written.
        {/if}
    </div>
{:else if operatorSteps.length > 0}
    <div class="note" role="status" data-testid="operator-steps">
        <b>
            {steps} of this {ended ? 'run' : 'plan'}
            {are} no tool that Tumult provides. The operator allowed {operatorSteps.length === 1
                ? 'it'
                : 'each one'} in the tool policy.
        </b>
        <ul>
            {#each operatorSteps as line, i (i)}
                <li>{line}</li>
            {/each}
        </ul>
    </div>
{/if}
{#if oldForm}
    <div class="note" role="status" data-testid="plan-old-form">
        The file is in {oldForm.reason}
    </div>
{/if}
{#if lacks.length > 0}
    <div class="note" role="status" data-testid="plan-warnings">
        <b>
            A fault of this plan lacks what keeps it in bounds. You may ask for the run; an agent
            may not.
        </b>
        <ul>
            {#each lacks as warning (warning.rule)}
                <li><span class="mono">{warning.rule}</span>: {warning.reason}</li>
            {/each}
        </ul>
    </div>
{/if}

<style>
    .note {
        margin: var(--space-3) 0;
        padding: var(--space-3);
        border: var(--border-width-sm) solid color-mix(in srgb, var(--warn) 55%, var(--border));
        border-radius: var(--radius-xl);
        line-height: var(--line-height-body);
    }
    ul {
        margin: var(--space-2) 0 0;
        padding-left: var(--space-4);
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        overflow-wrap: anywhere;
    }
</style>
