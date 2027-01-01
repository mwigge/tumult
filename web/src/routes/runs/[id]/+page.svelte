<script lang="ts">
    import { ALLOWED_TESTS } from '#lib/allowed.js';
    import { page } from '$app/state';
    import { onMount } from 'svelte';
    import { ACTIVE_RUN_STATES, api } from '#lib/api.js';
    import { planVars, runContext } from '#lib/run-params.js';
    import { runWhy } from '#lib/run-why.js';
    import type { DryRunScope, ExperimentDetail, MeResponse, RunDetail, Span } from '#lib/types.js';
    import Waterfall from '#lib/components/Waterfall.svelte';
    import SpanDrawer from '#lib/components/SpanDrawer.svelte';
    import RollbackActions from '#lib/components/RollbackActions.svelte';
    import { offersApprove, ownRunBlocked } from '#lib/approval.js';
    import RunHeader from '#lib/components/RunHeader.svelte';
    import ApprovalActions from '#lib/components/ApprovalActions.svelte';
    import AuditTimeline from '#lib/components/AuditTimeline.svelte';
    import ScopeSummary from '#lib/components/ScopeSummary.svelte';
    import RunAlerts from '#lib/components/RunAlerts.svelte';
    import RunImpactPanel from '#lib/components/RunImpactPanel.svelte';
    import RunLooksPanel from '#lib/components/RunLooksPanel.svelte';
    import RunWhy from '#lib/components/RunWhy.svelte';
    import PlanNotes from '#lib/components/PlanNotes.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    const id = $derived(page.params.id ?? '');

    let detail = $state<RunDetail | null>(null);
    let error = $state<string | null>(null);
    let me = $state<MeResponse | null>(null);
    let telemetry = $state<ExperimentDetail | null>(null);
    let selected = $state<Span | null>(null);
    // The planned blast radius: the definition of the run with its vars,
    // fetched once via the dry-run endpoint (Viewer-level; executes nothing).
    // A registered definition never changes, so this is the plan the run
    // had. It is not what the run did: a run can end before its method.
    let scope = $state<DryRunScope | null>(null);
    let scopeFailed = $state(false);
    // The steps under an entry of the operator: what the run keeps from before
    // its first step, and until then what the dry run says.
    let plannedSteps = $state<string[]>([]);
    const ended = $derived(detail !== null && detail.run.ended_at_ns !== null);
    const operatorSteps = $derived(detail?.operator_steps ?? (ended ? [] : plannedSteps));
    const stepsUnknown = $derived.by(() => {
        if (!detail || detail.operator_steps) return null;
        // A run that never started ran no step.
        if (ended) return detail.run.started_at_ns && detail.run.experiment_id ? 'run' : null;
        return scopeFailed ? 'plan' : null;
    });

    // Approvers and admins may decide; only admins may break glass. The server
    // enforces both regardless — these only hide what the role cannot use.
    const canDecide = $derived(
        me
            ? !me.auth_required ||
                  (me.authenticated && (me.role === 'approver' || me.role === 'admin'))
            : false,
    );
    const isAdmin = $derived(
        me ? !me.auth_required || (me.authenticated && me.role === 'admin') : false,
    );

    const youMayApprove = $derived.by(() => {
        const request = detail?.approval.request;
        if (!request || ownRunBlocked(request)) return false;
        return offersApprove(
            { canDecide, isAdmin },
            request.approver_role,
            detail?.approval.cannot_approve,
        );
    });

    // Set by /runs/new when a gated start redirected here: shows the
    // "awaiting approval" notice while the run is still pending.
    const awaitingTier = $derived(page.url.searchParams.get('awaiting'));

    // Operators and up may stop runs; missing role counts as viewer. When the
    // daemon has no users (open local mode) anyone may.
    const canStop = $derived(
        me ? !me.auth_required || (me.authenticated && !!me.role && me.role !== 'viewer') : false,
    );
    // A run has the id of its evidence from its start, so a run that failed
    // before it stored any has an id and no evidence.
    let noEvidence = $state(false);
    const active = $derived(detail !== null && ACTIVE_RUN_STATES.has(detail.run.state));

    // An error of the run itself says why already.
    const why = $derived(
        ended && !detail?.run.error && telemetry?.evidence
            ? runWhy(telemetry.experiment.status, telemetry.evidence)
            : null,
    );

    /** A run that can still change. */
    const follows = (state: string) => ACTIVE_RUN_STATES.has(state) || state === 'rollback_pending';

    // The actor of the triggering (enqueued) audit event, else the first
    // audit entry that carries an actor.
    const triggerActor = $derived.by(() => {
        if (!detail) return null;
        return (
            detail.audit.find((a) => a.event === 'enqueued')?.actor ??
            detail.audit.find((a) => a.actor)?.actor ??
            null
        );
    });

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
    });

    // Poll the run (and, once linked, its experiment telemetry) every 2s while
    // the state is active. Telemetry lags the run record — the batch span
    // exporter's final flush lands after the state flips — so a terminal run
    // whose spans have not arrived yet keeps polling for a short grace window
    // before the loop stops. The cleanup clears the pending tick, so no
    // intervals leak. `readAgain` polls at once, after a request changed a run
    // that no longer polls: a newer poll takes the place of an older one.
    let readAgain = () => {};
    $effect(() => {
        const runId = id;
        let cancelled = false;
        let latest = 0;
        let timer: ReturnType<typeof setTimeout> | null = null;
        let lateTicks = 0;
        detail = null;
        telemetry = null;
        noEvidence = false;
        error = null;
        scope = null;
        scopeFailed = false;
        plannedSteps = [];

        async function poll() {
            const mine = ++latest;
            const stale = () => cancelled || mine !== latest;
            if (timer) clearTimeout(timer);
            try {
                const d = await api.run(runId);
                if (stale()) return;
                detail = d;
                error = null;
                if (!scope && !scopeFailed) {
                    try {
                        const { env, target } = runContext(d.audit);
                        const vars = planVars(d.run.params_json);
                        const r = await api.dryRun(d.run.registry_id, vars, env, target);
                        if (stale()) return;
                        if (r.valid) {
                            scope = r.plan.scope;
                            plannedSteps = r.operator_steps ?? [];
                        } else scopeFailed = true;
                    } catch {
                        if (!stale()) scopeFailed = true;
                    }
                }
                if (d.run.experiment_id) {
                    try {
                        const t = await api.experiment(d.run.experiment_id);
                        if (!stale()) telemetry = t;
                    } catch {
                        // Telemetry lags the run record; keep the previous snapshot.
                    }
                }
                if (stale()) return;
                if (ACTIVE_RUN_STATES.has(d.run.state)) {
                    timer = setTimeout(poll, 2000);
                } else if (
                    d.run.experiment_id &&
                    (!telemetry || telemetry.spans.length === 0) &&
                    lateTicks < 10
                ) {
                    // Terminal but spans not ingested yet: bounded grace polling.
                    lateTicks += 1;
                    timer = setTimeout(poll, 2000);
                } else if (!telemetry) {
                    noEvidence = true;
                }
            } catch (e) {
                if (stale()) return;
                if (!detail) {
                    error = String(e);
                } else if (follows(detail.run.state)) {
                    // Transient failure mid-run, or after an administrator
                    // settled a rollback: keep the last snapshot, retry.
                    timer = setTimeout(poll, 2000);
                }
            }
        }

        readAgain = () => void poll();
        void poll();
        return () => {
            cancelled = true;
            if (timer) clearTimeout(timer);
        };
    });
</script>

{#if !detail}
    <PageHeader title="Run" back={{ href: '/runs', label: 'runs' }} />
{/if}
{#if error && !detail}
    <State kind="error" panel>{error}</State>
{:else if !detail}
    <State kind="loading" height={120} style="margin-bottom: var(--space-4)" />
    <State kind="loading" height={320} />
{:else}
    {const run = $derived(detail.run)}
    <RunHeader
        {run}
        runId={id}
        {active}
        {canStop}
        {awaitingTier}
        {triggerActor}
        blockedHint={detail.approval.cannot_approve?.hint ?? null}
        {youMayApprove}
    />

    {#if why && run.experiment_id}
        <RunWhy {why} experimentId={run.experiment_id} />
    {/if}

    {#key id}
        <RollbackActions runId={id} runState={run.state} {isAdmin} onsettled={() => readAgain()} />
    {/key}

    <PlanNotes {operatorSteps} {ended} unknown={stepsUnknown} />

    {#if telemetry && !active}
        <RunLooksPanel detail={telemetry} />
    {/if}

    {#if scope}
        <Panel
            title="Planned blast radius"
            style="margin-bottom: var(--space-4)"
            data-testid="run-scope"
        >
            <ScopeSummary {scope} env={runContext(detail.audit).env} />
            <div class="plan-note" data-testid="run-scope-plan">
                What the definition of this run plans to hit. It is a plan, not a measure of what
                the run did.
            </div>
        </Panel>
    {/if}

    <Panel title="Telemetry" style="margin-bottom: var(--space-4)">
        {#if !run.experiment_id || (active && !telemetry)}
            <State kind="empty">
                Nothing to show yet. The steps show here once the run has started.
            </State>
        {:else if !telemetry && noEvidence}
            <State kind="empty">This run kept no record of its steps.</State>
        {:else if !telemetry}
            <State kind="loading" height={200} />
        {:else if telemetry.spans.length === 0}
            <State kind="empty">
                No trace of this run yet. Its steps show here when it arrives.
            </State>
        {:else}
            <Waterfall spans={telemetry.spans} onselect={(s) => (selected = s)} />
            <div class="exp-link">
                <a href="/experiments/{run.experiment_id}">open the full experiment view →</a>
            </div>
        {/if}
    </Panel>

    {#if run.experiment_id && !active}
        <RunAlerts run={run.experiment_id} />
        <RunImpactPanel runId={id} />
    {/if}

    {#if !detail.approval.request && detail.approval.note}
        <p data-testid="run-allowed">
            This run {detail.approval.note}.
            <a href={ALLOWED_TESTS}>See all allowed tests</a>
        </p>
    {/if}
    <ApprovalActions
        runId={id}
        runState={run.state}
        approval={detail.approval}
        audit={detail.audit}
        {canDecide}
        {isAdmin}
    />

    <AuditTimeline audit={detail.audit} />

    {#if selected && telemetry}
        <SpanDrawer span={selected} logs={telemetry.logs} onclose={() => (selected = null)} />
    {/if}
{/if}

<style>
    .exp-link {
        margin-top: var(--space-3);
        font-size: var(--font-size-xs);
    }
    .plan-note {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin-top: var(--space-2);
    }
</style>
