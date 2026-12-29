<script lang="ts">
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtTs, shortId } from '#lib/api.js';
    import {
        adminApproves,
        daemonPlace,
        needsAdmin,
        offersApprove,
        OWN_RUN,
        ownRunBlocked,
    } from '#lib/approval.js';
    import { paramsText, planVars } from '#lib/run-params.js';
    import type { ApprovalQueue, ApprovalQueueRow, MeResponse } from '#lib/types.js';
    import AllowedTests from '#lib/components/AllowedTests.svelte';
    import BoundTools from '#lib/components/BoundTools.svelte';
    import Badge from '#lib/components/Badge.svelte';
    import PlanNotes from '#lib/components/PlanNotes.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import { onRow } from '#lib/rows.js';

    let rows = $state<ApprovalQueueRow[] | null>(null);
    let error = $state<string | null>(null);
    let daemonEnvironment = $state<string | null>(null);
    // For an admin: names that do not say whether they are production.
    let environmentNotes = $state<string[]>([]);
    let me = $state<MeResponse | null>(null);

    let openId = $state<string | null>(null);
    let notes: Record<string, string> = $state({});
    // Per-row action feedback: errors stick until the next attempt.
    let rowErrors: Record<string, string> = $state({});
    let busy = $state(false);
    // The binding of each request the reader saw first. The page polls, so a
    // request can change under the reader.
    let readBindings: Record<string, number> = $state({});

    function keep({ queue, daemon_environment, environment_notes }: ApprovalQueue) {
        rows = queue;
        daemonEnvironment = daemon_environment ?? null;
        environmentNotes = environment_notes ?? [];
        for (const row of queue) readBindings[row.run_id] ??= row.binding;
    }

    // Approvers and admins may decide, and an admin approves tier T3. The
    // server enforces it regardless; this only hides buttons the role cannot
    // use.
    const canDecide = $derived(
        me
            ? !me.auth_required ||
                  (me.authenticated && (me.role === 'approver' || me.role === 'admin'))
            : false,
    );
    const isAdmin = $derived(
        me ? !me.auth_required || (me.authenticated && me.role === 'admin') : false,
    );

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
    });

    // Poll the queue every 5s for as long as the page is open; the cleanup
    // clears the pending tick, so no timers leak.
    $effect(() => {
        let cancelled = false;
        let timer: ReturnType<typeof setTimeout> | null = null;

        async function poll() {
            try {
                const r = await api.approvals();
                if (cancelled) return;
                keep(r);
                error = null;
            } catch (e) {
                if (cancelled) return;
                // Keep the last snapshot on transient failures once loaded.
                if (!rows) error = String(e);
            }
            if (!cancelled) timer = setTimeout(poll, 5000);
        }

        void poll();
        return () => {
            cancelled = true;
            if (timer) clearTimeout(timer);
        };
    });

    async function refresh() {
        try {
            const r = await api.approvals();
            keep(r);
            error = null;
        } catch (e) {
            if (!rows) error = String(e);
        }
    }

    async function decide(row: ApprovalQueueRow, approve: boolean) {
        const runId = row.run_id;
        if (busy) return;
        busy = true;
        const errs = { ...rowErrors };
        delete errs[runId];
        rowErrors = errs;
        try {
            const note = notes[runId]?.trim() || undefined;
            await (approve ? api.approveRun(runId, row, note) : api.rejectRun(runId, note));
            await refresh();
        } catch (e) {
            rowErrors = { ...rowErrors, [runId]: String(e) };
        } finally {
            busy = false;
        }
    }

    // The steps of each opened request under an entry of the operator, from
    // the dry run of its plan. `null` when the daemon did not say.
    let operatorSteps: Record<string, string[] | null> = $state({});
    // What the test of each opened request does, in the words of its file.
    let itsWords: Record<string, string | null> = $state({});

    async function readSteps(row: ApprovalQueueRow) {
        try {
            const { run } = await api.run(row.run_id);
            const vars = planVars(run.params_json);
            const seen = await api.dryRun(run.registry_id, vars, row.env, row.target ?? undefined);
            operatorSteps[row.run_id] = seen.valid ? (seen.operator_steps ?? []) : null;
            itsWords[row.run_id] = seen.valid
                ? (seen.plan.scope.blast_radius ?? seen.plan.description)
                : null;
        } catch {
            operatorSteps[row.run_id] = null;
        }
    }

    function toggle(row: ApprovalQueueRow) {
        openId = openId === row.run_id ? null : row.run_id;
        if (openId) void readSteps(row);
    }

    /** Remaining TTL; `soon` (under 1h left, or lapsed) gets the warn tone, and says so. */
    function remaining(ns: number): { text: string; soon: boolean } {
        const ms = ns / 1_000_000 - Date.now();
        if (ms <= 0) return { text: 'expired', soon: true };
        const m = Math.floor(ms / 60_000);
        if (m >= 60) return { text: `${Math.floor(m / 60)}h ${m % 60}m`, soon: false };
        return { text: `${m}m ${Math.floor((ms % 60_000) / 1000)}s, soon`, soon: true };
    }
</script>

<PageHeader
    title="Approvals"
    sub={rows
        ? `${rows.length} pending. ${daemonPlace(daemonEnvironment)}`
        : 'runs that wait until a person approves them'}
/>

{#each environmentNotes as note (note)}
    <p class="env-note" role="status">{note}</p>
{/each}

<Panel scroll>
    {#if error}
        <State kind="error">The list of runs that wait did not load: {error}</State>
    {:else if !rows}
        <State kind="loading" height={200} />
    {:else if rows.length === 0}
        <State kind="empty">
            No run waits for approval. A run of a test that nobody allowed waits here until an admin
            approves it. Ask for one in <a href="/runs/new">New run</a>.
        </State>
    {:else}
        <table class="data">
            <thead>
                <tr>
                    <th></th>
                    <th>Definition</th>
                    <th>Run</th>
                    <th>Tier</th>
                    <th>Env</th>
                    <th>Requested</th>
                    <th>Expires</th>
                    <th>Approver</th>
                    {#if canDecide}
                        <th>Note</th>
                        <th></th>
                    {/if}
                </tr>
            </thead>
            <tbody>
                {#each rows as row (row.run_id)}
                    {const ttl = $derived(remaining(row.expires_at_ns))}
                    {const ownBlocked = $derived(canDecide ? ownRunBlocked(row) : null)}
                    {const mayApprove = $derived(
                        !ownBlocked &&
                            offersApprove(
                                { canDecide, isAdmin },
                                row.approver_role,
                                row.cannot_approve,
                            ),
                    )}
                    <tr class="clickable" onclick={onRow(() => toggle(row))}>
                        <td style="color: var(--text-faint)">
                            {openId === row.run_id ? '▾' : '▸'}
                        </td>
                        <td>
                            <button
                                class="row-button"
                                aria-expanded={openId === row.run_id}
                                onclick={() => toggle(row)}
                            >
                                {row.definition_name ?? '—'}
                            </button>
                            {#if row.schedule_name}
                                <a href="/schedules">schedule {row.schedule_name}</a>
                            {/if}
                            {#if row.break_glass}
                                <Badge
                                    tone="warn"
                                    title="break-glass override by {row.break_glass_by ??
                                        '?'}{row.break_glass_justification
                                        ? `: ${row.break_glass_justification}`
                                        : ''}"
                                    label="break-glass"
                                />
                            {/if}
                        </td>
                        <td class="mono" style="color: var(--text-dim)">
                            <a href="/runs/{row.run_id}" onclick={(e) => e.stopPropagation()}>
                                {shortId(row.run_id)}
                            </a>
                        </td>
                        <td><Badge kind="tier" value={row.tier} /></td>
                        <td>{row.env}{row.env_stated === false ? ' (not stated)' : ''}</td>
                        <td title={fmtTs(row.requested_at_ns)}>
                            {row.requested_by} · {fmtAgo(row.requested_at_ns)}
                        </td>
                        <td
                            class="mono"
                            class:warn-text={ttl.soon}
                            title={fmtTs(row.expires_at_ns)}
                        >
                            {ttl.text}
                        </td>
                        <td>one {row.approver_role}</td>
                        {#if canDecide}
                            <td onclick={(e) => e.stopPropagation()}>
                                {#if !ownBlocked}
                                    <input
                                        type="text"
                                        aria-label="Decision note"
                                        placeholder="decision note…"
                                        bind:value={notes[row.run_id]}
                                    />
                                {/if}
                            </td>
                            <td onclick={(e) => e.stopPropagation()}>
                                <div class="actions">
                                    {#if mayApprove}
                                        <button
                                            class="btn"
                                            onclick={() => decide(row, true)}
                                            disabled={busy ||
                                                row.binding !== readBindings[row.run_id]}
                                        >
                                            Approve
                                        </button>
                                    {/if}
                                    {#if !ownBlocked}
                                        <button
                                            class="btn danger"
                                            onclick={() => decide(row, false)}
                                            disabled={busy}
                                        >
                                            Reject
                                        </button>
                                    {/if}
                                </div>
                            </td>
                        {/if}
                    </tr>
                    {const adminOnly = $derived(
                        canDecide && needsAdmin({ canDecide, isAdmin }, row.approver_role),
                    )}
                    {#if rowErrors[row.run_id] || row.cannot_approve || ownBlocked || adminOnly || row.binding > 1}
                        <tr class="msg-row">
                            <td colspan={canDecide ? 10 : 8}>
                                <div class="msg">
                                    {#if row.cannot_approve}
                                        <span class="blocked-text">{row.cannot_approve.hint}</span>
                                    {:else if ownBlocked}
                                        <span class="blocked-text">{ownBlocked}</span>
                                    {:else if adminOnly}
                                        <span class="blocked-text">{adminApproves(row.tier)}</span>
                                    {/if}
                                    {#if row.binding > 1}
                                        <span class="blocked-text">
                                            This request changed after the run was asked for.
                                            <a href="/runs/{row.run_id}">Read what changed</a>
                                            {#if row.binding !== readBindings[row.run_id]}
                                                <button
                                                    class="btn"
                                                    onclick={() =>
                                                        (readBindings[row.run_id] = row.binding)}
                                                >
                                                    I read the change
                                                </button>
                                            {/if}
                                        </span>
                                    {/if}
                                    {#if rowErrors[row.run_id]}
                                        <span class="err-text">{rowErrors[row.run_id]}</span>
                                    {/if}
                                </div>
                            </td>
                        </tr>
                    {/if}
                    {#if openId === row.run_id}
                        <tr class="detail-row">
                            <td colspan={canDecide ? 10 : 8}>
                                <div class="in-view">
                                    {#if itsWords[row.run_id]}
                                        <p data-testid="what-it-does">{itsWords[row.run_id]}</p>
                                    {/if}
                                    {#if row.asked_by_you && mayApprove}
                                        <p class="dim">{OWN_RUN}</p>
                                    {/if}
                                    <PlanNotes
                                        operatorSteps={operatorSteps[row.run_id] ?? []}
                                        unknown={operatorSteps[row.run_id] === null ? 'plan' : null}
                                    />
                                </div>
                                <div class="detail">
                                    <div>
                                        <h2>Parameters</h2>
                                        <pre class="mono params">{paramsText(row.params_json)}</pre>
                                    </div>
                                    <div>
                                        <h2>Pin hash</h2>
                                        <div class="mono dim hash">{row.pin_hash}</div>
                                        <h2>Tools</h2>
                                        <BoundTools tools={row.tools} binding={row.binding} />
                                        {#if row.target}
                                            <h2>Target</h2>
                                            <div class="dim">{row.target}</div>
                                        {/if}
                                    </div>
                                </div>
                            </td>
                        </tr>
                    {/if}
                {/each}
            </tbody>
        </table>
    {/if}
</Panel>

<AllowedTests />

<style>
    .warn-text {
        color: var(--warn);
    }
    .msg-row td {
        background: var(--bg-raised);
        padding: var(--space-1) var(--space-3);
    }
    /* Not on the cell: a cell that is a flex box is as high as its content,
       so its line is not the one of its row. */
    .msg {
        display: flex;
        gap: var(--space-3);
    }
    .env-note {
        color: var(--warn);
        font-size: var(--font-size-xs);
        margin: 0 0 var(--space-3);
    }
    .err-text {
        color: var(--fail);
        font-size: var(--font-size-xs);
    }
    .blocked-text {
        color: var(--warn);
        font-size: var(--font-size-xs);
    }
    /* On a phone the table is wider than the screen: a note stays in view. */
    .in-view {
        position: sticky;
        left: 0;
        max-width: calc(100vw - 3 * var(--space-5));
    }
    .detail {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: var(--space-4);
        padding: var(--space-2) var(--space-1);
    }
    .detail h2 {
        font-size: var(--font-size-xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-sm);
        color: var(--text-dim);
        margin: 0 0 var(--space-2);
    }
    .params {
        margin: 0;
        font-size: var(--font-size-xs);
        white-space: pre-wrap;
        word-break: break-word;
        color: var(--text-dim);
    }
    .dim {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .hash {
        word-break: break-all;
    }
</style>
