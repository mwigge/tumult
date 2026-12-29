<script lang="ts">
    import { onMount } from 'svelte';
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { ACTIVE_RUN_STATES, api, fmtAgo, fmtDuration, fmtTs, shortId } from '#lib/api.js';
    import type { MeResponse, RunRow } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import Segmented from '#lib/components/Segmented.svelte';
    import StatusBadge from '#lib/components/StatusBadge.svelte';
    import { runTimeNs, runWaitNs } from '#lib/duration.js';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import { onRow } from '#lib/rows.js';
    import { oneOf, withParam } from '#lib/tabs.js';

    // Client-side state filter: '' = all, 'active' = anything in
    // ACTIVE_RUN_STATES, otherwise one terminal state.
    const FILTERS = [
        '',
        'active',
        'passed',
        'deviated',
        'failed',
        'aborted',
        'orphaned',
        'rollback_pending',
    ];

    let rows = $state<RunRow[] | null>(null);
    let error = $state<string | null>(null);
    let me = $state<MeResponse | null>(null);
    // The filter lives in the URL (`?state=`), so a reload or a shared link keeps it.
    const filter = $derived(oneOf(page.url.searchParams, 'state', FILTERS));
    function setFilter(next: string) {
        goto(withParam(page.url.searchParams, 'state', next || null), {
            replace: true,
            reset: false,
        });
    }

    // Global halt: two-step arm/confirm — the first click arms for 5s, the
    // second fires. No bare one-click kill switch.
    let haltArmed = $state(false);
    let halting = $state(false);
    let haltNote = $state<string | null>(null);
    let haltTimer: ReturnType<typeof setTimeout> | null = null;

    // Operators and up may launch runs; missing role counts as viewer. When
    // the daemon has no users (open local mode) anyone may run.
    const canRun = $derived(
        me ? !me.auth_required || (me.authenticated && !!me.role && me.role !== 'viewer') : false,
    );

    const shown = $derived(
        rows?.filter((r) =>
            filter === ''
                ? true
                : filter === 'active'
                  ? ACTIVE_RUN_STATES.has(r.state)
                  : r.state === filter,
        ) ?? null,
    );

    const activeCount = $derived(rows?.filter((r) => ACTIVE_RUN_STATES.has(r.state)).length ?? 0);

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
        refresh();
        return () => {
            if (haltTimer) clearTimeout(haltTimer);
        };
    });

    async function refresh() {
        try {
            const r = await api.runs();
            rows = r.runs;
            error = null;
        } catch (e) {
            if (!rows) error = String(e);
        }
    }

    function disarm() {
        haltArmed = false;
        if (haltTimer) {
            clearTimeout(haltTimer);
            haltTimer = null;
        }
    }

    async function halt() {
        if (halting) return;
        if (!haltArmed) {
            haltArmed = true;
            haltTimer = setTimeout(disarm, 5000);
            return;
        }
        disarm();
        halting = true;
        haltNote = null;
        try {
            const r = await api.stopAllRuns();
            haltNote = `Halt requested — ${r.stopped} run${r.stopped === 1 ? '' : 's'} stopping${
                r.skipped_terminal > 0 ? `, ${r.skipped_terminal} already terminal` : ''
            }.`;
        } catch (e) {
            haltNote = `Halt failed: ${String(e)}`;
        } finally {
            halting = false;
        }
        await refresh();
    }

    // The same rule as the header of a run: see `#lib/duration`.
    function nowNs(): number {
        return Date.now() * 1e6;
    }
</script>

<PageHeader
    title="Runs"
    sub={shown ? `${shown.length} run${shown.length === 1 ? '' : 's'}` : 'newest first'}
>
    <div class="controls">
        <Segmented
            label="run state"
            options={FILTERS.map((f) => ({ value: f, label: f === '' ? 'all' : f }))}
            value={filter}
            onchange={setFilter}
        />
        {#if canRun}
            {#if activeCount > 0}
                <button
                    class={['btn halt', { danger: haltArmed }]}
                    onclick={halt}
                    disabled={halting}
                >
                    {halting
                        ? 'Halting…'
                        : haltArmed
                          ? `Confirm halt ${activeCount} active run${activeCount === 1 ? '' : 's'}`
                          : 'Halt all'}
                </button>
            {/if}
            <button class="primary" onclick={() => goto('/runs/new')}>New run</button>
        {/if}
    </div>
</PageHeader>

{#if haltNote}
    <div class="panel halt-note">{haltNote}</div>
{/if}

<Panel scroll>
    {#if error}
        <State kind="error">Failed to load runs: {error}</State>
    {:else if !shown}
        <State kind="loading" height={240} />
    {:else if shown.length === 0}
        {#if rows?.length === 0}
            <State
                kind="empty"
                action={{ href: '/runs/new', label: 'start the first one with New run' }}
            >
                No runs yet:
            </State>
        {:else}
            <State kind="empty">No runs match this filter.</State>
        {/if}
    {:else}
        <table class="data">
            <thead>
                <tr>
                    <th>State</th><th>Definition</th><th>ID</th><th>Queued</th>
                    <th>Waited</th><th>Run time</th><th>Rollback</th><th>Error</th>
                </tr>
            </thead>
            <tbody>
                {#each shown as row (row.id)}
                    <tr class="clickable" onclick={onRow(() => goto(`/runs/${row.id}`))}>
                        <td><StatusBadge status={row.state} /></td>
                        <td>
                            <a class="row-link" href="/runs/{row.id}">
                                {row.definition_name ?? row.registry_id}
                            </a>
                        </td>
                        <td class="mono" style="color: var(--text-dim)">{shortId(row.id)}</td>
                        <td title={fmtTs(row.queued_at_ns)}>{fmtAgo(row.queued_at_ns)}</td>
                        <td class="mono">{fmtDuration(runWaitNs(row, nowNs()))}</td>
                        <td class="mono">{fmtDuration(runTimeNs(row, nowNs()))}</td>
                        <td>
                            {#if row.state === 'rollback_pending'}
                                <Badge tone="warn" label="rollback pending" />
                            {:else if row.rollback_status && row.rollback_status !== 'not_needed'}
                                <Badge
                                    kind="rollback"
                                    value={row.rollback_status}
                                    label="rollback {row.rollback_status}"
                                />
                            {:else}
                                <span style="color: var(--text-faint)">—</span>
                            {/if}
                        </td>
                        <td class="err" title={row.error ?? ''}>{row.error ?? ''}</td>
                    </tr>
                {/each}
            </tbody>
        </table>
    {/if}
</Panel>

<style>
    .controls {
        margin-left: auto;
        display: flex;
        gap: var(--space-2);
        flex-wrap: wrap;
        align-items: center;
    }
    .halt:hover {
        border-color: var(--fail);
    }
    .halt.danger {
        font-weight: var(--font-weight-strong);
    }
    .halt-note {
        margin-bottom: var(--space-4);
        font-size: var(--font-size-md);
        color: var(--text-dim);
    }
    .err {
        max-width: 260px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
</style>
