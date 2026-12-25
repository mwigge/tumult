<script lang="ts">
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtIn, fmtInterval, fmtTs } from '#lib/api.js';
    import { eachRunNow } from '#lib/allowed.js';
    import type {
        DryRunResponse,
        MeResponse,
        PlannedRun,
        RegistryEntry,
        Schedule,
    } from '#lib/types.js';
    import AllowTest from '#lib/components/AllowTest.svelte';
    import Badge from '#lib/components/Badge.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    const PRESETS: { label: string; seconds: number }[] = [
        { label: 'every 15m', seconds: 900 },
        { label: 'hourly', seconds: 3600 },
        { label: 'every 6h', seconds: 21600 },
        { label: 'daily', seconds: 86400 },
        { label: 'weekly', seconds: 604800 },
    ];

    let me = $state<MeResponse | null>(null);
    let schedules = $state<Schedule[] | null>(null);
    let error = $state<string | null>(null);

    // Create form.
    let registry = $state<RegistryEntry[] | null>(null);
    let newName = $state('');
    let newRegistryId = $state('');
    let newInterval = $state(3600);
    let newEnv = $state('dev');
    let newVars = $state('');
    let createError = $state<string | null>(null);
    let creating = $state(false);
    // What the first click on Create found: each run would wait. The second
    // click makes the schedule. Another input asks again.
    let waits = $state<{ dry: DryRunResponse; run: PlannedRun; key: string } | null>(null);
    const formKey = $derived(JSON.stringify([newRegistryId, newEnv.trim(), newVars.trim()]));
    const told = $derived(waits?.key === formKey ? waits : null);

    // Row actions: enable/disable is safe; delete uses the per-row arm/confirm
    // pattern (first click arms, second within 5s deletes).
    let deleteArmedId = $state<string | null>(null);
    let rowError = $state<string | null>(null);
    let busy = $state(false);

    // Mutations are operator-level; viewing is open to every role. Open local
    // mode (no users) allows everything.
    const canMutate = $derived(
        me ? !me.auth_required || (me.authenticated && !!me.role && me.role !== 'viewer') : false,
    );

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
        refresh();
        api.registry()
            .then((r) => (registry = r.definitions))
            .catch(() => (registry = []));
    });

    async function refresh() {
        try {
            const r = await api.schedules();
            schedules = r.schedules;
            error = null;
        } catch (e) {
            if (!schedules) error = String(e);
        }
    }

    /** Optional vars as a JSON object string; empty means none. */
    function parseVars(): Record<string, string> | null {
        const raw = newVars.trim();
        if (raw === '') return {};
        try {
            const parsed: unknown = JSON.parse(raw);
            if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return null;
            return Object.fromEntries(Object.entries(parsed).map(([k, v]) => [k, String(v)]));
        } catch {
            return null;
        }
    }

    /** Read what each run of the form would wait for; nothing when it would not. */
    async function look(run: PlannedRun) {
        const key = formKey;
        const dry = await api.dryRun(run.registry_id, run.vars, run.env);
        // The daemon says itself why it makes no schedule of a plan it refuses.
        const context = dry?.valid ? dry.execution_context : null;
        const stops =
            dry?.valid && (dry.needs_approval || context?.binding?.allowed_here === false);
        waits = stops ? { dry, run, key } : null;
    }

    async function create() {
        if (creating) return;
        const vars = parseVars();
        if (vars === null) {
            createError =
                'The vars cannot be read. Write them as names and values, such as {"host": "db-1"}.';
            return;
        }
        creating = true;
        createError = null;
        try {
            const run = { registry_id: newRegistryId, vars, env: newEnv.trim() || 'dev' };
            if (!told) {
                await look(run);
                if (waits) return;
            }
            await api.createSchedule({ ...run, name: newName.trim(), interval_s: newInterval });
            waits = null;
            newName = '';
            newVars = '';
            await refresh();
        } catch (e) {
            createError = String(e);
        } finally {
            creating = false;
        }
    }

    async function act(fn: () => Promise<unknown>) {
        if (busy) return;
        busy = true;
        rowError = null;
        try {
            await fn();
            await refresh();
        } catch (e) {
            rowError = String(e);
        } finally {
            busy = false;
        }
    }

    const toggleEnabled = (s: Schedule) => act(() => api.setScheduleEnabled(s.id, !s.enabled));

    function confirmDelete(s: Schedule) {
        if (deleteArmedId !== s.id) {
            deleteArmedId = s.id;
            setTimeout(() => {
                if (deleteArmedId === s.id) deleteArmedId = null;
            }, 5000);
            return;
        }
        deleteArmedId = null;
        act(() => api.deleteSchedule(s.id));
    }
</script>

<PageHeader
    title="Schedules"
    sub={schedules
        ? `${schedules.length} recurring run${schedules.length === 1 ? '' : 's'}`
        : 'runs that start again and again by themselves'}
/>

<Panel style="margin-bottom: var(--space-4)" scroll>
    {#if error}
        <State kind="error">Failed to load schedules: {error}</State>
    {:else if !schedules}
        <State kind="loading" height={160} />
    {:else if schedules.length === 0}
        <State kind="empty">
            No schedules yet. A schedule runs an experiment again and again, such as each day.
            {canMutate ? 'Make the first one below.' : 'An operator can make one.'}
        </State>
    {:else}
        <table class="data">
            <thead>
                <tr>
                    <th>Name</th><th>Definition</th><th>Interval</th><th>Next fire</th>
                    <th>Last run</th><th>Env</th><th>Status</th><th>Created by</th>
                    {#if canMutate}<th></th>{/if}
                </tr>
            </thead>
            <tbody>
                {#each schedules as s (s.id)}
                    <tr>
                        <td>{s.name}</td>
                        <td>{s.definition_name ?? s.registry_id}</td>
                        <td class="mono">{fmtInterval(s.interval_s)}</td>
                        <td title={fmtTs(s.next_run_at_ns)}>
                            {s.enabled ? fmtIn(s.next_run_at_ns) : '—'}
                        </td>
                        <td>
                            {#if s.last_run_id}
                                <a href="/runs/{s.last_run_id}">
                                    {s.last_run_at_ns ? fmtAgo(s.last_run_at_ns) : 'view'}
                                </a>
                            {:else}
                                <span style="color: var(--text-faint)">never</span>
                            {/if}
                        </td>
                        <td>{s.env}</td>
                        <td><Badge kind="switch" value={s.enabled ? 'enabled' : 'disabled'} /></td>
                        <td>{s.created_by ?? '—'}</td>
                        {#if canMutate}
                            <td>
                                <div class="actions">
                                    <button
                                        class="btn"
                                        onclick={() => toggleEnabled(s)}
                                        disabled={busy}
                                    >
                                        {s.enabled ? 'Disable' : 'Enable'}
                                    </button>
                                    <button
                                        class="btn danger"
                                        onclick={() => confirmDelete(s)}
                                        disabled={busy}
                                    >
                                        {deleteArmedId === s.id ? 'Confirm?' : 'Delete'}
                                    </button>
                                </div>
                            </td>
                        {/if}
                    </tr>
                {/each}
            </tbody>
        </table>
        {#if rowError}<State kind="error" style="margin-top: var(--space-2)">
                {rowError}
            </State>{/if}
    {/if}
</Panel>

{#if canMutate}
    <Panel title="New schedule">
        {#if registry && registry.length === 0}
            <State kind="empty">
                There is no experiment to repeat yet. Write your first one in
                <a href="/author">Author</a>: pick a fault, and Tumult writes the file.
            </State>
        {:else}
            <form
                class="create"
                onsubmit={(e) => {
                    e.preventDefault();
                    create();
                }}
            >
                <label>
                    Name
                    <input
                        type="text"
                        bind:value={newName}
                        placeholder="hourly cpu stress"
                        autocomplete="off"
                        required
                    />
                </label>
                <label>
                    Definition
                    <select bind:value={newRegistryId} required>
                        <option value="" disabled>pick an experiment…</option>
                        {#each registry ?? [] as d (d.id)}
                            <option value={d.id}>{d.name}</option>
                        {/each}
                    </select>
                </label>
                <label>
                    Interval
                    <select bind:value={newInterval}>
                        {#each PRESETS as p (p.seconds)}
                            <option value={p.seconds}>{p.label}</option>
                        {/each}
                    </select>
                </label>
                <label>
                    Environment
                    <input type="text" bind:value={newEnv} placeholder="dev" />
                </label>
                <label>
                    Vars (optional JSON object)
                    <input type="text" bind:value={newVars} placeholder={'{"host": "db-1"}'} />
                </label>
                <div>
                    <button
                        class="primary"
                        type="submit"
                        disabled={creating ||
                            !newName.trim() ||
                            !newRegistryId ||
                            (told?.dry.valid && !told.dry.allowed)}
                    >
                        {creating
                            ? 'Creating…'
                            : told
                              ? 'Create it, its runs may wait'
                              : 'Create schedule'}
                    </button>
                </div>
            </form>
            {#if told}
                {@const seen = told}
                <div data-testid="schedule-waits">
                    <p>No schedule was made yet. {eachRunNow(seen.dry)}</p>
                    <AllowTest dry={seen.dry} run={seen.run} onallowed={() => look(seen.run)} />
                </div>
            {:else}
                <div class="hint">
                    Each run of a schedule follows the same rules as a run you start yourself. When
                    its runs would wait for an approval, this page says so first.
                </div>
            {/if}
            {#if createError}<State kind="error" style="margin-top: var(--space-3)">
                    {createError}
                </State>{/if}
        {/if}
    </Panel>
{/if}

<style>
    .btn {
        white-space: nowrap;
    }
    .create {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
        gap: var(--space-3) var(--space-5);
        align-items: end;
    }
    .create label {
        display: flex;
        flex-direction: column;
        gap: var(--space-1);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    .hint {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin-top: var(--space-3);
    }
</style>
