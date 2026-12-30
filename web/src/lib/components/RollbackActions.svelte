<script lang="ts">
    // The panel of a run whose rollback failed. The run waits for an
    // administrator, who retries the rollback or closes the run without it.
    // Both ask first. The answer stays on the page when the run is over.
    import { tick } from 'svelte';
    import { api } from '#lib/api.js';
    import { settled, settleFailed, type SettleAct } from '#lib/rollback.js';
    import type { RunExecState } from '#lib/types.js';
    import Panel from './Panel.svelte';

    let {
        runId,
        runState,
        isAdmin,
        onsettled,
    }: {
        runId: string;
        runState: RunExecState;
        isAdmin: boolean;
        /** Read the run again: the daemon answered. */
        onsettled: () => void;
    } = $props();

    const ACTS = {
        retry: {
            open: 'Retry the rollback',
            confirm: 'Confirm retry',
            copy: 'This runs the rollback steps of the run once more, on the real system. Fix what stopped them first. When they complete, the run ends as aborted. When they fail, the run waits here again.',
            send: api.retryRollback,
        },
        close: {
            open: 'Close the run',
            confirm: 'Confirm close',
            copy: 'This tries the rollback one last time. When it fails again, the run ends as aborted without it, and no one can retry the rollback after that. The fault may still be active: undo it by hand first.',
            send: api.closeRollback,
        },
    } as const;
    const CHOICES: readonly SettleAct[] = ['retry', 'close'];

    const pending = $derived(runState === 'rollback_pending');

    let asks = $state<SettleAct | null>(null);
    let busy = $state(false);
    let error = $state<string | null>(null);
    let said = $state<{ over: boolean; text: string } | null>(null);
    let answer = $state<HTMLElement>();
    const openers = $state<Partial<Record<SettleAct, HTMLButtonElement>>>({});

    function ask(act: SettleAct) {
        asks = asks === act ? null : act;
        error = null;
        said = null;
    }

    function cancel(act: SettleAct) {
        ask(act);
        openers[act]?.focus();
    }

    async function settle(act: SettleAct) {
        if (busy) return;
        busy = true;
        error = null;
        try {
            said = settled(act, await ACTS[act].send(runId));
            asks = null;
            // The buttons go, so the focus moves to what the daemon said.
            await tick();
            answer?.focus();
        } catch (e) {
            error = settleFailed(e);
        } finally {
            busy = false;
            onsettled();
        }
    }
</script>

{#if pending || said || error}
    <Panel
        title="Failed rollback"
        style="margin-bottom: var(--space-4)"
        data-testid="rollback-actions"
    >
        {#if pending}
            <p class="copy">
                The rollback of this run did not complete, so its fault may still be active.
                {#if !isAdmin}
                    An administrator can retry the rollback or close the run here.
                {/if}
            </p>
        {/if}

        {#if said}
            <p
                class={['copy', { warn: !said.over }]}
                role="status"
                tabindex="-1"
                bind:this={answer}
            >
                {said.text}
            </p>
        {/if}

        {#if pending && isAdmin}
            <div class="actions">
                {#each CHOICES as act (act)}
                    <button
                        class={['btn', { danger: act === 'close' }]}
                        aria-expanded={asks === act}
                        disabled={busy}
                        onclick={() => ask(act)}
                        bind:this={openers[act]}
                    >
                        {ACTS[act].open}
                    </button>
                {/each}
            </div>
            {#if asks}
                {const act = $derived(asks)}
                <div class="ask">
                    <p class="copy warn" id="rollback-copy">{ACTS[act].copy}</p>
                    <div class="actions">
                        <!-- Not disabled while busy: it would lose the focus. -->
                        <button
                            class={['btn', { danger: act === 'close' }]}
                            aria-describedby="rollback-copy"
                            aria-disabled={busy}
                            onclick={() => settle(act)}
                        >
                            {busy ? 'Rolling back…' : ACTS[act].confirm}
                        </button>
                        <button class="btn" disabled={busy} onclick={() => cancel(act)}>
                            Cancel
                        </button>
                    </div>
                </div>
            {/if}
        {/if}

        {#if error}
            <p class="copy fail" role="alert">{error}</p>
        {/if}
    </Panel>
{/if}

<style>
    .copy {
        font-size: var(--font-size-md);
        line-height: var(--line-height-body);
        margin: 0;
    }
    .copy + .copy {
        margin-top: var(--space-2);
    }
    .warn {
        color: var(--warn);
    }
    .fail {
        color: var(--fail);
        margin-top: var(--space-2);
    }
    .actions {
        flex-wrap: wrap;
        margin-top: var(--space-3);
    }
    .ask {
        margin-top: var(--space-3);
        padding: var(--space-3);
        border: var(--border-width-sm) solid color-mix(in srgb, var(--warn) 55%, var(--border));
        border-radius: var(--radius-xl);
    }
    .btn[aria-disabled='true'] {
        opacity: 0.5;
        cursor: default;
    }
</style>
