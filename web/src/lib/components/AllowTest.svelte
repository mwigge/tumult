<script lang="ts">
    // Whether an admin allowed the test of a dry run where it would run, what
    // that changes for this plan, and the button that allows it.
    import { tick } from 'svelte';
    import { api } from '#lib/api.js';
    import AllowReasons from '#lib/components/AllowReasons.svelte';
    import {
        ALLOWED_TESTS,
        allowanceOf,
        beforeText,
        eachRun,
        forLimitedUsers,
        isStopped,
        pageToSend,
        placeName,
        whomToAsk,
    } from '#lib/allowed.js';
    import type { DryRunResponse, PlannedRun } from '#lib/types.js';

    let {
        dry,
        run,
        onallowed,
    }: {
        dry: DryRunResponse;
        /** The run that the dry run is of. */
        run: PlannedRun;
        /** Make the dry run again: the daemon allowed the test. */
        onallowed: () => Promise<void> | void;
    } = $props();

    const allowance = $derived(allowanceOf(dry));
    const place = $derived(placeName(run.env, run.target));

    let busy = $state(false);
    let error = $state<string | null>(null);
    let box = $state<HTMLElement>();

    async function allow() {
        if (busy) return;
        busy = true;
        error = null;
        try {
            await api.allowTest({
                ...run,
                execution_hash: dry.valid ? dry.execution_hash : undefined,
            });
            await onallowed();
            // The button is gone, so the focus moves to what changed.
            await tick();
            box?.focus();
        } catch (e) {
            error = String(e);
        } finally {
            busy = false;
        }
    }
</script>

{#if allowance && !isStopped(dry)}
    <div class="allow" data-testid="allow-test" role="status" tabindex="-1" bind:this={box}>
        {#if allowance.allowed_here}
            <p><b>This test is allowed in {place}.</b> {eachRun(allowance)}</p>
            <AllowReasons reasons={allowance.stops} />
        {:else}
            <p><b>{beforeText(dry, place)}</b></p>
            <AllowReasons reasons={allowance.changed ?? []} />
            <p>
                Once it is allowed: {eachRun(allowance)}
            </p>
            <AllowReasons reasons={allowance.stops} />
            <p>{forLimitedUsers(run.env)}</p>
            {#if allowance.you_may_change}
                <button class="btn" aria-disabled={busy} onclick={allow}>
                    {busy ? 'Allowing…' : `Allow this test in ${place}`}
                </button>
                <p class="hint">
                    It counts for this test with these values and the tools it has now. After a
                    change of one of them you allow it again.
                </p>
            {:else}
                <p>{whomToAsk(allowance)}</p>
                {#if !allowance.kept_by_operator}
                    {const link = $derived(pageToSend(location.origin, run))}
                    <p><a class="mono" href={link}>{link}</a></p>
                {/if}
            {/if}
        {/if}
        <p class="hint"><a href={ALLOWED_TESTS}>See all allowed tests</a></p>
        {#if error}<p class="fail" role="alert">The test was not allowed: {error}</p>{/if}
    </div>
{/if}

<style>
    .allow {
        margin: var(--space-3) 0;
        padding: var(--space-3);
        border: var(--border-width-sm) solid var(--border);
        border-radius: var(--radius-xl);
        line-height: var(--line-height-body);
    }
    p {
        margin: 0 0 var(--space-2);
    }
    p:last-child {
        margin-bottom: 0;
    }
    a {
        overflow-wrap: anywhere;
    }
    .btn {
        margin-bottom: var(--space-2);
    }
    .btn[aria-disabled='true'] {
        opacity: 0.5;
        cursor: default;
    }
    .fail {
        color: var(--fail);
    }
</style>
