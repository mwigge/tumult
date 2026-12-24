<script lang="ts">
    // T10 approval chain panel for a gated run: request metadata, recorded
    // decisions, and the actions — approve/reject with an optional note, plus
    // the admin-only two-step break-glass override (open the form, then
    // confirm with a justification).
    import { api, fmtAgo, fmtTs } from '#lib/api.js';
    import {
        daemonPlace,
        needsAdmin,
        offersApprove,
        OWN_RUN,
        ownRunBlocked,
        requestChanges,
    } from '#lib/approval.js';
    import type { ApprovalDecision, RunAuditEntry, RunDetail, RunExecState } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import BoundTools from './BoundTools.svelte';
    import Panel from './Panel.svelte';
    import State from './State.svelte';

    let {
        runId,
        runState,
        approval,
        audit = [],
        canDecide,
        isAdmin,
    }: {
        runId: string;
        runState: RunExecState;
        approval: RunDetail['approval'];
        audit?: RunAuditEntry[];
        canDecide: boolean;
        isAdmin: boolean;
    } = $props();

    /** How each decision reads. A void approval no longer counts. */
    const DECISION_TEXT = {
        approved: '✓ approved',
        rejected: '✗ rejected',
        voided: 'approval void',
    };

    /** A decision in words, and that the approver is the one who asked. */
    function decisionText(d: ApprovalDecision, requestedBy: string): string {
        const text = DECISION_TEXT[d.decision];
        return d.decision === 'approved' && d.approver === requestedBy
            ? `${text} by the person who asked for it`
            : text;
    }

    // The binding the reader saw first. The page polls, so the request can
    // change under the reader: a release waits until they say they read it.
    // svelte-ignore state_referenced_locally
    let readBinding = $state(approval.request?.binding);
    const changedUnderReader = $derived(approval.request?.binding !== readBinding);

    let approvalNote = $state('');
    let approvalBusy = $state(false);
    let approvalError = $state<string | null>(null);

    let breakGlassOpen = $state(false);
    let breakGlassJustification = $state('');
    let breakGlassBusy = $state(false);
    let breakGlassError = $state<string | null>(null);

    async function decide(approve: boolean) {
        const shown = approval.request;
        if (approvalBusy || !shown) return;
        approvalBusy = true;
        approvalError = null;
        try {
            const note = approvalNote.trim() || undefined;
            await (approve ? api.approveRun(runId, shown, note) : api.rejectRun(runId, note));
            approvalNote = '';
            // Polling continues on its own cadence and picks up the transition.
        } catch (e) {
            approvalError = String(e);
        } finally {
            approvalBusy = false;
        }
    }

    async function breakGlass() {
        const shown = approval.request;
        if (breakGlassBusy || !shown) return;
        breakGlassError = null;
        if (breakGlassJustification.trim().length < 10) {
            breakGlassError = 'justification must be at least 10 characters';
            return;
        }
        breakGlassBusy = true;
        try {
            await api.breakGlass(runId, shown, breakGlassJustification.trim());
            breakGlassOpen = false;
            breakGlassJustification = '';
            // Polling continues on its own cadence; the run transitions to queued.
        } catch (e) {
            breakGlassError = String(e);
        } finally {
            breakGlassBusy = false;
        }
    }

    /** Remaining approval TTL; `soon` (under 1h left, or lapsed) gets warn, and says so. */
    function expiry(ns: number): { text: string; soon: boolean } {
        const ms = ns / 1_000_000 - Date.now();
        if (ms <= 0) return { text: 'expired', soon: true };
        const m = Math.floor(ms / 60_000);
        if (m >= 60) return { text: `${Math.floor(m / 60)}h ${m % 60}m`, soon: false };
        return { text: `${m}m ${Math.floor((ms % 60_000) / 1000)}s, soon`, soon: true };
    }
</script>

{#if approval.request}
    {@const req = approval.request}
    {@const ttl = expiry(req.expires_at_ns)}
    {@const ownBlocked = ownRunBlocked(req)}
    <Panel style="margin-bottom: var(--space-4)">
        <h2>
            Approval chain
            <Badge kind="tier" value={req.tier} />
            {#if req.break_glass}
                <Badge
                    tone="warn"
                    title={req.break_glass_justification ?? 'no justification recorded'}
                    label="break-glass by {req.break_glass_by ?? '?'}"
                />
            {/if}
            {#if req.consumed_at_ns !== null}
                <Badge tone="neutral" title={fmtTs(req.consumed_at_ns)} label="consumed" />
            {/if}
        </h2>

        <div class="ap-meta">
            <div>
                <span class="label-caps">Env</span><b>
                    {req.env}{req.env_stated === false ? ' (not stated)' : ''}
                </b>
            </div>
            <div><span class="label-caps">Target</span><b>{req.target ?? '—'}</b></div>
            <div>
                <span class="label-caps">Requested by</span>
                <b title={fmtTs(req.requested_at_ns)}>
                    {req.requested_by} · {fmtAgo(req.requested_at_ns)}
                </b>
            </div>
            <div>
                <span class="label-caps">Expires</span>
                <b class="mono" class:warn-text={ttl.soon} title={fmtTs(req.expires_at_ns)}>
                    {ttl.text}
                </b>
            </div>
            <div>
                <span class="label-caps">Approvals</span><b
                    class="mono"
                    data-testid="approval-count"
                >
                    {req.approved_count}/{req.quorum_required}
                </b>
            </div>
            <div>
                <span class="label-caps">Pin</span>
                <b class="mono" title={req.pin_hash}>{req.pin_hash.slice(0, 16)}…</b>
            </div>
        </div>

        <BoundTools tools={req.tools} binding={req.binding} changes={requestChanges(audit)} />

        {#if approval.decisions.length > 0}
            <div class="audit decisions">
                {#each approval.decisions as d, i (i)}
                    <div class="entry">
                        <span class="mono ts">{fmtTs(d.decided_at_ns)}</span>
                        <span class="event {d.decision === 'approved' ? 'ok-text' : 'fail-text'}">
                            {decisionText(d, req.requested_by)}
                        </span>
                        <span class="actor">{d.approver}</span>
                        <span class="detail">{d.note ?? ''}</span>
                    </div>
                {/each}
            </div>
        {:else}
            <State kind="empty" style="padding: var(--space-2) 0">No decisions yet.</State>
        {/if}

        {#if runState === 'pending_approval' && approval.cannot_approve}
            <div class="blocked-line" role="status">{approval.cannot_approve.hint}</div>
        {:else if runState === 'pending_approval' && canDecide && ownBlocked}
            <div class="blocked-line" role="status">{ownBlocked}</div>
        {:else if runState === 'pending_approval' && canDecide}
            {#if req.asked_by_you}
                <p class="binds">{OWN_RUN}</p>
            {/if}
            <p class="binds">
                {daemonPlace(req.daemon_environment)}
                {#if needsAdmin({ canDecide, isAdmin }, req.approver_role)}
                    An administrator approves a run of tier {req.tier}.
                {/if}
                One approval binds this plan and its tools to its environment and target, for this run.
            </p>
        {/if}

        {#if runState === 'pending_approval' && canDecide}
            <div class="ap-actions">
                {#if !ownBlocked}
                    <input
                        type="text"
                        aria-label="Decision note"
                        placeholder="decision note…"
                        bind:value={approvalNote}
                    />
                {/if}
                {#if !ownBlocked && offersApprove({ canDecide, isAdmin }, req.approver_role, approval.cannot_approve)}
                    <button
                        class="btn"
                        onclick={() => decide(true)}
                        disabled={approvalBusy || changedUnderReader}
                    >
                        Approve
                    </button>
                {/if}
                {#if !ownBlocked}
                    <button
                        class="btn danger"
                        onclick={() => decide(false)}
                        disabled={approvalBusy}
                    >
                        Reject
                    </button>
                {/if}
                {#if isAdmin && !breakGlassOpen}
                    <button class="btn glass" onclick={() => (breakGlassOpen = true)}>
                        Break glass
                    </button>
                {/if}
            </div>
            {#if changedUnderReader}
                <div class="blocked-line" role="status">
                    The request changed while you had this page open.
                    <button class="btn" onclick={() => (readBinding = req.binding)}>
                        I read the change
                    </button>
                </div>
            {/if}
            {#if approvalError}
                <div class="err-line">{approvalError}</div>
            {/if}
        {/if}

        {#if runState === 'pending_approval' && isAdmin && breakGlassOpen}
            <div class="glass-form">
                <p class="warn-copy">
                    Break glass starts the run without an approval. The override is audited and
                    creates compliance debt. Use it only when no one can approve the run.
                </p>
                <textarea
                    rows="3"
                    aria-label="Justification"
                    placeholder="justification (min 10 characters)…"
                    bind:value={breakGlassJustification}></textarea>
                <div class="ap-actions">
                    <button
                        class="btn glass"
                        onclick={breakGlass}
                        disabled={breakGlassBusy ||
                            changedUnderReader ||
                            breakGlassJustification.trim().length < 10}
                    >
                        {breakGlassBusy ? 'Overriding…' : 'Confirm break glass'}
                    </button>
                    <button
                        class="btn"
                        onclick={() => (breakGlassOpen = false)}
                        disabled={breakGlassBusy}
                    >
                        Cancel
                    </button>
                    {#if breakGlassError}
                        <span class="err-line">{breakGlassError}</span>
                    {/if}
                </div>
            </div>
        {/if}
    </Panel>
{/if}

<style>
    .audit {
        max-height: 420px;
        overflow-y: auto;
    }
    .entry {
        display: flex;
        gap: var(--space-3);
        padding: var(--space-1) 0;
        font-size: var(--font-size-xs);
        border-bottom: var(--border-width-sm) solid
            color-mix(in srgb, var(--border) 50%, transparent);
        align-items: baseline;
    }
    .event {
        flex: 0 0 150px;
    }
    .actor {
        color: var(--text-dim);
        flex: 0 0 110px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .detail {
        color: var(--text-dim);
        min-width: 0;
    }
    .ap-meta {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        gap: var(--space-3) var(--space-5);
        margin-bottom: var(--space-3);
    }
    .ap-meta b {
        font-weight: var(--font-weight-strong);
        font-size: var(--font-size-xl);
    }
    .decisions {
        max-height: 200px;
        margin-bottom: var(--space-3);
    }
    .ok-text {
        color: var(--ok);
    }
    .fail-text {
        color: var(--fail);
    }
    .warn-text {
        color: var(--warn);
    }
    .ap-actions {
        display: flex;
        gap: var(--space-2);
        align-items: center;
        flex-wrap: wrap;
        margin-top: var(--space-3);
    }
    .ap-actions input {
        flex: 1;
        min-width: 220px;
    }
    .btn.glass {
        border-color: var(--warn);
        color: var(--warn);
    }
    .glass-form {
        margin-top: var(--space-3);
        padding: var(--space-3);
        border: var(--border-width-sm) solid color-mix(in srgb, var(--warn) 55%, var(--border));
        border-radius: var(--radius-xl);
    }
    .warn-copy {
        color: var(--warn);
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
        margin: 0 0 var(--space-3);
    }
    .glass-form textarea {
        width: 100%;
        resize: vertical;
    }
    .err-line {
        color: var(--fail);
        font-size: var(--font-size-xs);
        margin-top: var(--space-2);
    }
    .blocked-line {
        color: var(--warn);
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
        margin-top: var(--space-3);
    }
    .binds {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
        margin: var(--space-3) 0 0;
    }
    /* A phone has no room for the columns: the detail goes below them. */
    @media (max-width: 800px) {
        .entry {
            flex-wrap: wrap;
            gap: var(--space-1) var(--space-3);
        }
        .event,
        .actor {
            flex: 0 1 auto;
        }
        .detail {
            flex: 1 1 100%;
            overflow-wrap: anywhere;
        }
    }
</style>
