<script lang="ts">
    // Which steps of a GameDay an admin allowed in an environment, what each
    // run of a step waits for, what stops a step, and one button that allows
    // the rest. The button comes after the look at each step.
    import { api } from '#lib/api.js';
    import {
        ALLOWED_TESTS,
        allowanceOf,
        beforeText,
        eachRun,
        forLimitedUsers,
        isStopped,
        whomToAsk,
    } from '#lib/allowed.js';
    import AllowReasons from '#lib/components/AllowReasons.svelte';
    import PlanRefusals from '#lib/components/PlanRefusals.svelte';
    import ScopeSummary from '#lib/components/ScopeSummary.svelte';
    import State from '#lib/components/State.svelte';
    import type { DryRunResponse, GameDayDetail } from '#lib/types.js';

    let { steps, env }: { steps: GameDayDetail['experiments']; env: string } = $props();

    interface Look {
        id: string;
        name: string;
        dry: DryRunResponse | null;
        error: string | null;
    }

    let looks = $state<Look[]>([]);
    // The environment the looks are of.
    let seenEnv = $state('');
    let busy = $state(false);
    let failed = $state<string[]>([]);

    const current = $derived(looks.length > 0 && seenEnv === env);
    // A step that would not start for another reason is not allowed either.
    const stopped = (look: Look) => !!look.error || isStopped(look.dry);
    const open = $derived(
        looks.filter((look) => !stopped(look) && allowanceOf(look.dry)?.allowed_here === false),
    );
    const asks = $derived(open.map((look) => allowanceOf(look.dry)).find((one) => one !== null));

    async function look(at: string) {
        // One experiment can be more than one step.
        const once = steps.filter(
            (step, i) => steps.findIndex((s) => s.registry_id === step.registry_id) === i,
        );
        const found: Look[] = [];
        for (const step of once) {
            const seen: Look = {
                id: step.registry_id,
                name: step.name ?? step.path,
                dry: null,
                error: null,
            };
            try {
                seen.dry = await api.dryRun(step.registry_id, {}, at);
            } catch (e) {
                seen.error = String(e);
            }
            found.push(seen);
        }
        looks = found;
        seenEnv = at;
    }

    async function check() {
        if (busy || !env) return;
        busy = true;
        failed = [];
        await look(env);
        busy = false;
    }

    async function allowAll() {
        if (busy || !current) return;
        busy = true;
        failed = [];
        const at = seenEnv;
        for (const step of open) {
            try {
                await api.allowTest({
                    registry_id: step.id,
                    vars: {},
                    env: at,
                    execution_hash: step.dry?.valid ? step.dry.execution_hash : undefined,
                });
            } catch (e) {
                failed.push(`${step.name}: ${String(e)}`);
            }
        }
        await look(at);
        busy = false;
    }
</script>

<div class="allow" data-testid="allow-gameday">
    <p>
        An admin has to approve each step that nobody allowed in the environment. Look at the steps
        first: this page says which ones wait, and an admin can allow them here.
    </p>
    <button class="btn" disabled={busy || !env} onclick={check}>
        {busy ? 'Looking…' : env ? `Look at the steps in ${env}` : 'Look at the steps'}
    </button>
    {#if current}
        <ul role="status">
            {#each looks as step (step.id)}
                {const allowance = $derived(allowanceOf(step.dry))}
                <li>
                    <b>{step.name}</b>
                    {#if step.error}
                        <State kind="error">This step would not start: {step.error}</State>
                    {:else if step.dry && !step.dry.valid && !step.dry.refusals?.length}
                        <State kind="error">This step would not start: {step.dry.error}</State>
                    {:else if stopped(step)}
                        <PlanRefusals refusals={step.dry?.refusals ?? []} />
                    {:else if allowance}
                        <div>
                            {allowance.allowed_here
                                ? `Allowed in ${seenEnv}.`
                                : `${beforeText(step.dry, seenEnv)} Once it is allowed:`}
                            {eachRun(allowance)}
                        </div>
                        <AllowReasons
                            reasons={[...(allowance.changed ?? []), ...allowance.stops]}
                        />
                    {/if}
                    {#if step.dry?.valid}
                        <ScopeSummary scope={step.dry.plan.scope} env={seenEnv} />
                    {/if}
                </li>
            {/each}
        </ul>
        {#if asks}
            <p>{forLimitedUsers(seenEnv)}</p>
            {#if asks.you_may_change}
                <button class="btn" disabled={busy} onclick={allowAll}>
                    Allow {open.length === 1 ? '1 step' : `${open.length} steps`} in {seenEnv}
                </button>
            {:else}
                <p>
                    {whomToAsk(asks)}
                    {#if !asks.kept_by_operator}
                        <a class="mono" href={location.href}>{location.href}</a>
                    {/if}
                </p>
            {/if}
        {:else if looks.every((step) => allowanceOf(step.dry)?.allowed_here)}
            <p><b>Every step is allowed in {seenEnv}.</b></p>
        {/if}
        {#each failed as line (line)}
            <State kind="error">Not allowed: {line}</State>
        {/each}
        <p class="hint"><a href={ALLOWED_TESTS}>See all allowed tests</a></p>
    {/if}
</div>

<style>
    .allow {
        margin: var(--space-3) 0;
        line-height: var(--line-height-body);
    }
    ul {
        padding-left: var(--space-4);
    }
    li {
        margin-bottom: var(--space-3);
    }
</style>
