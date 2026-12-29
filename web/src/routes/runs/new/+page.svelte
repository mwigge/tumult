<script lang="ts">
    import { draftHref } from '#lib/drafts.js';
    import { onMount } from 'svelte';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { api, fmtAgo, fmtTs, shortId } from '#lib/api.js';
    import { dryRunBlocked, whoApproves } from '#lib/approval.js';
    import AllowTest from '#lib/components/AllowTest.svelte';
    import Badge from '#lib/components/Badge.svelte';
    import PlanNotes from '#lib/components/PlanNotes.svelte';
    import PlanRefusals from '#lib/components/PlanRefusals.svelte';
    import ScopeSummary from '#lib/components/ScopeSummary.svelte';
    import type {
        DryRunResponse,
        DryRunStep,
        MeResponse,
        PlannedRun,
        RegistryDefinition,
        RegistryEntry,
    } from '#lib/types.js';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import { onRow } from '#lib/rows.js';

    let me = $state<MeResponse | null>(null);
    let entries = $state<RegistryEntry[] | null>(null);
    let listError = $state<string | null>(null);

    let selectedId = $state<string | null>(null);
    let def = $state<RegistryDefinition | null>(null);
    let defError = $state<string | null>(null);

    let vars: Record<string, string> = $state({});
    let environment = $state('');
    let target = $state('');
    // The environment that the daemon suggested for the test, and not a person.
    let filledIn = '';
    let dry = $state<DryRunResponse | null>(null);
    // Identity of the definition+vars the last dry-run validated; the start
    // button is armed only while the current inputs still match it.
    let dryKey = $state<string | null>(null);
    // The run that the dry run is of.
    let dryRun = $state<PlannedRun | null>(null);
    let dryRunning = $state(false);
    let dryError = $state<string | null>(null);
    let starting = $state(false);
    let startError = $state<string | null>(null);

    // Operators and up may launch runs; missing role counts as viewer. When
    // the daemon has no users (open local mode) anyone may run.
    const canRun = $derived(
        me ? !me.auth_required || (me.authenticated && !!me.role && me.role !== 'viewer') : false,
    );
    const readOnlyNote = $derived(
        me?.auth_required && (!me.authenticated || !me.role || me.role === 'viewer'),
    );

    /**
     * `${var}` placeholders in the definition TOON, in order of appearance,
     * deduped. Escaped `$${var}` and namespaced `${config.*}` / `${secrets.*}`
     * placeholders are not user parameters — they are skipped.
     */
    const placeholders: string[] = $derived.by(() => {
        if (!def) return [];
        const out: string[] = [];
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const seen = new Set<string>();
        for (const m of def.definition_toon.matchAll(/(?<!\$)\$\{([A-Za-z_][A-Za-z0-9_.]*)\}/g)) {
            const name = m[1];
            if (name.startsWith('config.') || name.startsWith('secrets.')) continue;
            if (!seen.has(name)) {
                seen.add(name);
                out.push(name);
            }
        }
        return out;
    });

    const allFilled = $derived(placeholders.every((p) => (vars[p] ?? '').trim() !== ''));

    const currentKey = $derived(
        selectedId
            ? JSON.stringify([
                  selectedId,
                  environment,
                  target,
                  ...placeholders.map((p) => vars[p] ?? ''),
              ])
            : null,
    );
    const dryValidForCurrent = $derived(
        dry !== null && dry.valid && dry.allowed && dryKey !== null && dryKey === currentKey,
    );

    // The different targets of the current dry-run plan, for the launch button.
    const affected = $derived(
        dry !== null && dry.valid ? dry.plan.scope.affects.targets.length : 0,
    );

    // Why no one could approve the run the dry run would ask for, as the API
    // says it; null when an approval could release it.
    const blocked = $derived(dryRunBlocked(dry));
    // While sign-in is off there is one identity, an admin.
    const role = $derived(me && !me.auth_required ? 'admin' : me?.role);
    const approves = $derived(whoApproves(dry, role));

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
        api.registry()
            .then((r) => {
                entries = r.definitions;
                // Deep link from the authoring flow: ?registry_id= preselects the
                // definition and skips straight to the parameter step. Unknown ids
                // are ignored (the user picks from the table as usual).
                const preselect = page.url.searchParams.get('registry_id');
                if (preselect && r.definitions.some((d) => d.id === preselect)) {
                    // A draft names where it runs and what it hits.
                    environment = page.url.searchParams.get('env') ?? '';
                    target = page.url.searchParams.get('target') ?? '';
                    void select(preselect);
                }
            })
            .catch((e) => (listError = String(e)));
    });

    async function select(id: string) {
        if (id === selectedId) return;
        selectedId = id;
        def = null;
        defError = null;
        dry = null;
        dryKey = null;
        startError = null;
        try {
            const r = await api.registryDefinition(id);
            if (selectedId !== id) return; // selection moved on while loading
            def = r.definition;
            vars = {};
            // What a person typed stays, and what the last test gave goes.
            if (!environment.trim() || environment === filledIn) {
                filledIn = r.suggested_environment ?? '';
                environment = filledIn;
            }
        } catch (e) {
            if (selectedId === id) defError = String(e);
        }
    }

    async function runDry() {
        if (!selectedId || !allFilled || !environment.trim() || dryRunning) return;
        const requestKey = currentKey;
        const requestId = selectedId;
        dryRunning = true;
        dryError = null;
        startError = null;
        try {
            const asked: PlannedRun = {
                registry_id: requestId,
                vars: Object.fromEntries(placeholders.map((p) => [p, vars[p] ?? ''])),
                env: environment.trim(),
                target: target.trim() || undefined,
            };
            const result = await api.dryRun(requestId, asked.vars, asked.env, asked.target);
            if (currentKey !== requestKey) return;
            dry = result;
            dryRun = asked;
            dryKey = requestKey;
        } catch (e) {
            dry = null;
            dryKey = null;
            dryError = String(e);
        } finally {
            dryRunning = false;
        }
    }

    async function start() {
        if (!selectedId || !dryValidForCurrent || !canRun || starting) return;
        starting = true;
        startError = null;
        try {
            const payload = Object.fromEntries(placeholders.map((p) => [p, vars[p] ?? '']));
            const r = await api.startRun(
                selectedId,
                payload,
                environment.trim(),
                target.trim() || undefined,
                dry?.valid ? dry.execution_hash : undefined,
            );
            // Gated runs land in pending_approval instead of starting; the detail
            // page shows the "awaiting approval" notice with a link to the queue.
            const qs = r.state === 'pending_approval' ? `?awaiting=${r.tier ?? ''}` : '';
            await goto(`/runs/${r.run_id}${qs}`);
        } catch (e) {
            startError = String(e);
            starting = false;
        }
    }

    function stepTimeout(s: DryRunStep): string {
        const t = s.timeout_s ?? s.provider?.timeout_s;
        return t !== null && t !== undefined ? `${t}s` : '—';
    }
</script>

<PageHeader title="New run" back={{ href: '/runs', label: 'runs' }}>
    {#if readOnlyNote}
        <span class="sub">
            {me?.role
                ? `Your role is ${me.role}: you can look, and not start a run. Ask an admin for the role operator.`
                : 'Sign in to start a run.'}
        </span>
    {/if}
</PageHeader>

<Panel title="1 · Definition" style="margin-bottom: var(--space-4)" scroll>
    {#if listError}
        <State kind="error">Failed to load the registry: {listError}</State>
    {:else if !entries}
        <State kind="loading" height={120} />
    {:else if entries.length === 0}
        <State kind="empty">
            There is no experiment to run yet. Write your first one in
            <a href="/author">Author</a>: pick a fault, and Tumult writes the file.
        </State>
    {:else}
        <table class="data">
            <thead>
                <tr>
                    <th></th><th>Name</th><th>ID</th><th>Hash</th><th>Registered by</th><th>
                        Registered
                    </th>
                </tr>
            </thead>
            <tbody>
                {#each entries as e (e.id)}
                    <tr
                        class="clickable"
                        class:selected={selectedId === e.id}
                        onclick={onRow(() => select(e.id))}
                    >
                        <td style="color: var(--accent)">{selectedId === e.id ? '●' : '○'}</td>
                        <td>
                            <button
                                class="row-button"
                                aria-pressed={selectedId === e.id}
                                onclick={() => select(e.id)}
                            >
                                {e.name}
                            </button>
                            {#if e.draft}
                                <a href={draftHref(e.draft)}>draft for {e.draft.environment}</a>
                            {/if}
                        </td>
                        <td class="mono" style="color: var(--text-dim)">{e.id}</td>
                        <td class="mono" style="color: var(--text-dim)">
                            {shortId(e.content_hash)}
                        </td>
                        <td>{e.registered_by ?? '—'}</td>
                        <td title={fmtTs(e.registered_at_ns)}>{fmtAgo(e.registered_at_ns)}</td>
                    </tr>
                {/each}
            </tbody>
        </table>
    {/if}
</Panel>

{#if selectedId}
    <Panel title="2 · Execution context and parameters" style="margin-bottom: var(--space-4)">
        <div class="params">
            <label>
                Environment<input type="text" bind:value={environment} placeholder="such as dev" />
            </label>
            <label>
                Target<input
                    type="text"
                    bind:value={target}
                    placeholder="Optional registered target"
                />
            </label>
        </div>
        {#if defError}
            <State kind="error">Failed to load the definition: {defError}</State>
        {:else if !def}
            <State kind="loading" height={60} />
        {:else if placeholders.length === 0}
            <State kind="empty">This definition has no parameters.</State>
        {:else}
            <div class="params">
                {#each placeholders as p (p)}
                    <label>
                        <span class="mono label-caps">{p}</span>
                        <input
                            type="text"
                            value={vars[p] ?? ''}
                            disabled={!canRun}
                            oninput={(e) => (vars[p] = e.currentTarget.value)}
                        />
                    </label>
                {/each}
            </div>
            {#if !allFilled}
                <div class="hint">Fill in every value, then you can make a dry run.</div>
            {/if}
        {/if}
    </Panel>

    <Panel title="3 · Dry-run preview" style="margin-bottom: var(--space-4)">
        <button
            class="primary"
            onclick={runDry}
            disabled={!canRun || !def || !allFilled || !environment.trim() || dryRunning}
        >
            {dryRunning ? 'Resolving…' : 'Dry run'}
        </button>
        {#if dryError}
            <State kind="error">Dry run failed: {dryError}</State>
        {:else if dry && !dry.valid}
            {#if !dry.refusals?.length}
                <State kind="error">This experiment cannot run as it is: {dry.error}</State>
            {/if}
            <PlanRefusals refusals={dry.refusals ?? []} />
        {:else if dry && dry.valid}
            {const plan = $derived(dry.plan)}
            {#if dry.execution_context}
                <p>
                    Environment: <b>{dry.execution_context.env}</b> · Target: {dry.execution_context
                        .target ??
                        (plan.scope?.target
                            ? `${plan.scope.target.system}, as the file says`
                            : 'none')} · Approval tier: {dry.execution_context.tier ??
                        'none, it may not run here yet'}
                </p>
                {#if blocked}<State kind="error" data-testid="dry-run-blocked">
                        {blocked.hint}
                    </State>{:else if approves}<p data-testid="who-approves">{approves}</p>{/if}
            {/if}
            <PlanRefusals refusals={dry.refusals} />
            <PlanNotes operatorSteps={dry.operator_steps} warnings={dry.warnings} />
            {#if dryRun}
                <AllowTest {dry} run={dryRun} onallowed={runDry} />
            {/if}
            {#if dry.binding_hash}<details>
                    <summary>For an operator who keeps the bindings file: the fingerprint</summary>
                    <code>
                        {dry.binding_hash}
                    </code>
                </details>{/if}
            <div class="plan">
                <div class="plan-head">
                    <b>{plan.title || def?.name}</b>
                    {#each plan.tags ?? [] as tag (tag)}
                        <Badge tone="neutral" label={tag} />
                    {/each}
                </div>
                {#if plan.description}
                    <p class="desc">{plan.description}</p>
                {/if}
                {#if plan.estimate}
                    <div class="estimate">
                        Estimate: {plan.estimate.expected_outcome ?? '—'}{plan.estimate
                            .expected_recovery_s != null
                            ? ` · recovery ~${plan.estimate.expected_recovery_s}s`
                            : ''}{plan.estimate.confidence
                            ? ` · confidence ${plan.estimate.confidence}`
                            : ''}
                    </div>
                {/if}
                <h3>Blast radius</h3>
                <ScopeSummary scope={plan.scope} env={dry.execution_context?.env} />
                {#if plan.hypothesis}
                    <h3>Hypothesis — {plan.hypothesis.title}</h3>
                    {#if plan.hypothesis.probes.length === 0}
                        <div class="hint">No probes.</div>
                    {:else}
                        <ul>
                            {#each plan.hypothesis.probes as probe, i (i)}
                                <li class="mono">{probe.name}</li>
                            {/each}
                        </ul>
                    {/if}
                {/if}
                <h3>Method ({plan.method.length} step{plan.method.length === 1 ? '' : 's'})</h3>
                {#if plan.method.length === 0}
                    <div class="hint">No method steps.</div>
                {:else}
                    <ol>
                        {#each plan.method as step, i (i)}
                            <li>
                                <span class="mono">{step.name}</span>
                                <span class="meta mono">
                                    {step.provider?.type ?? '?'} · {step.activity_type} · timeout {stepTimeout(
                                        step,
                                    )}
                                </span>
                            </li>
                        {/each}
                    </ol>
                {/if}
                <h3>Rollbacks ({plan.rollbacks.length})</h3>
                {#if plan.rollbacks.length === 0}
                    <div class="hint">No rollback steps.</div>
                {:else}
                    <ol>
                        {#each plan.rollbacks as step, i (i)}
                            <li>
                                <span class="mono">{step.name}</span>
                                <span class="meta mono">
                                    {step.provider?.type ?? '?'} · {step.activity_type} · timeout {stepTimeout(
                                        step,
                                    )}
                                </span>
                            </li>
                        {/each}
                    </ol>
                {/if}
            </div>
        {/if}
    </Panel>

    <Panel title="4 · Execute">
        {#if !canRun}
            <div class="hint">Starting runs requires the operator role or above.</div>
        {:else if dry && dry.valid && !dry.allowed}
            <div class="hint">The daemon would not start this run. The preview says why.</div>
        {:else if dry && dry.valid && !dryValidForCurrent}
            <div class="hint">
                Parameters changed since the dry run — dry run again before starting.
            </div>
        {:else if !dryValidForCurrent}
            <div class="hint">
                A valid dry run for the current parameters is required before starting.
            </div>
        {/if}
        <button
            class="primary"
            onclick={start}
            disabled={!dryValidForCurrent || !canRun || starting}
        >
            {starting
                ? 'Starting…'
                : affected > 0
                  ? `Start run — affects ${affected} target${affected === 1 ? '' : 's'}`
                  : 'Start run'}
        </button>
        {#if startError}
            <State kind="error">Failed to start the run: {startError}</State>
        {/if}
    </Panel>
{/if}

<style>
    tr.selected td {
        background: var(--bg-hover);
    }
    .params {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
        gap: var(--space-3) var(--space-5);
    }
    .params input {
        width: 100%;
    }
    .plan {
        margin-top: var(--space-3);
    }
    .plan-head {
        display: flex;
        align-items: center;
        gap: var(--space-2);
        flex-wrap: wrap;
    }
    .desc {
        color: var(--text-dim);
        font-size: var(--font-size-md);
        margin: var(--space-2) 0;
    }
    .estimate {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin-bottom: var(--space-2);
    }
    .plan h3 {
        font-size: var(--font-size-xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-md);
        color: var(--text-dim);
        margin: var(--space-3) 0 var(--space-1);
    }
    .plan ul,
    .plan ol {
        margin: var(--space-1) 0;
        padding-left: var(--space-6);
    }
    .plan li {
        padding: var(--space-1) 0;
        font-size: var(--font-size-md);
    }
    .plan li .meta {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin-left: var(--space-2);
    }
</style>
