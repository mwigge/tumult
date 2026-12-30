<script lang="ts">
    // One SLO: how it stands over its window, the days the lake counted, its
    // alerts, its file and every version. An approver activates a draft, so
    // it counts for DORA, or retires the SLO; the person who saved a draft
    // may not activate it. An operator edits the SLO in the guided flow, or
    // brings a retired one back as a draft. The API checks the role and the
    // rule again. The test advice says how hard to test the SLO now, and the
    // runs that named it are its tests: the way from the SLO to its evidence.
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { api, fmtTs } from '#lib/api.js';
    import { onRow } from '#lib/rows.js';
    import {
        alertText,
        bandText,
        budgetText,
        budgetTime,
        burnText,
        isSaver,
        mayDecide,
        maySave,
        NAME_AN_SLO_URL,
        percent,
        testRows,
        testThisSli,
        unmatchedText,
        windowText,
    } from '#lib/slos.js';
    import type { MeResponse, SloDetail, SloTestRun } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import MetaRow from '#lib/components/MetaRow.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    const id = $derived(page.params.id ?? '');

    let detail = $state<SloDetail | null>(null);
    let error = $state<string | null>(null);
    let tests = $state<SloTestRun[] | null>(null);
    let testsError = $state<string | null>(null);
    let me = $state<MeResponse | null>(null);
    let busy = $state(false);
    let refused = $state<string | null>(null);

    const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

    $effect(() => {
        const wanted = id;
        detail = null;
        error = null;
        api.slo(wanted)
            .then((answer) => {
                if (wanted === id) detail = answer;
            })
            .catch((e) => {
                if (wanted === id) error = reason(e);
            });
    });

    $effect(() => {
        const wanted = id;
        tests = null;
        testsError = null;
        api.sloRuns(wanted)
            .then((answer) => {
                if (wanted === id) tests = answer.runs;
            })
            .catch((e) => {
                if (wanted === id) testsError = reason(e);
            });
    });

    $effect(() => {
        api.me()
            .then((answer) => (me = answer))
            .catch(() => (me = null));
    });

    /** Make `change` to the SLO, then read it again; a refusal stays on the page. */
    async function act(change: () => Promise<unknown>) {
        busy = true;
        refused = null;
        try {
            await change();
            detail = await api.slo(id);
        } catch (e) {
            refused = reason(e);
        } finally {
            busy = false;
        }
    }

    const decide = (decision: 'activate' | 'retire') =>
        act(() => (decision === 'activate' ? api.activateSlo(id) : api.retireSlo(id)));

    /** Save the file of a retired SLO again: a new draft of the same SLO. */
    const bringBack = (current: SloDetail) => act(() => api.saveSlo(current.spec));

    const reading = (met: boolean | null) =>
        met === null ? 'no event to judge yet' : met ? 'the target is met' : 'the target is missed';
    const share = (good: number, valid: number) => (valid === 0 ? null : good / valid);
</script>

{#if error}
    <PageHeader title="SLO" back={{ href: '/slos', label: 'SLOs' }} />
    <State kind="error">Failed to load the SLO {id}: {error}</State>
{:else if !detail}
    <PageHeader title="SLO" back={{ href: '/slos', label: 'SLOs' }} />
    <State kind="loading" height={320} />
{:else}
    {const current = $derived(detail)}
    {const slo = $derived(detail.slo)}
    {const evaluation = $derived(slo.evaluation)}
    {const saver = $derived(isSaver(me, detail.versions[0]?.saved_by))}
    <PageHeader
        title={slo.name}
        back={{ href: '/slos', label: 'SLOs' }}
        sub="{slo.id} · {slo.service}{slo.environment ? ` · ${slo.environment}` : ''}"
    >
        <Badge kind="slo" value={slo.status} />
        {#if maySave(me) || mayDecide(me)}
            <div class="decide">
                {#if maySave(me)}
                    <a class="btn" href="/slos/new?from={encodeURIComponent(slo.id)}">Edit</a>
                    {#if slo.status === 'retired'}
                        <button
                            class="btn primary"
                            disabled={busy}
                            onclick={() => bringBack(current)}
                        >
                            Bring back as draft
                        </button>
                    {/if}
                {/if}
                {#if mayDecide(me) && slo.status === 'draft' && !saver}
                    <button class="btn primary" disabled={busy} onclick={() => decide('activate')}>
                        Activate
                    </button>
                {/if}
                {#if mayDecide(me) && slo.status !== 'retired'}
                    <button class="btn" disabled={busy} onclick={() => decide('retire')}>
                        Retire
                    </button>
                {/if}
            </div>
        {/if}
    </PageHeader>

    {#if refused}
        <State kind="error">The SLO was not changed: {refused}</State>
    {/if}
    {#if slo.status === 'draft' && saver}
        <p class="note">
            A draft counts its days but not for DORA. You saved it, so another person has to
            activate it: a user with the approver or the admin role.
        </p>
    {:else if slo.status === 'draft'}
        <p class="note">
            A draft counts its days but not for DORA. An approver who did not save it activates it.
        </p>
    {:else if slo.status === 'retired'}
        <p class="note">
            A retired SLO is no longer counted. Bring it back as a draft to count it again; an
            approver then activates it.
        </p>
    {/if}
    {#if detail.unmatched_operations}
        <p class="note warn" data-testid="slo-unmatched">
            {unmatchedText(slo.service, detail.spec.sli.source, detail.unmatched_operations)}
        </p>
    {/if}

    <MetaRow>
        <Panel variant="meta" title="Attainment">
            <b class="mono">{percent(evaluation.attainment)}</b>
            <p class="small">{reading(evaluation.met)}</p>
        </Panel>
        <Panel variant="meta" title="Error budget">
            <b class="mono">{budgetText(evaluation.budget_left)}</b>
            <p class="small">{budgetTime(slo.target, slo.window_days)} in the window</p>
        </Panel>
        <Panel variant="meta" title="Burn rate">
            <b class="mono">{burnText(evaluation.burn_rate)}</b>
            <p class="small">last day {burnText(evaluation.burn_rate_last_day)}</p>
        </Panel>
        <Panel variant="meta" title="Objective">
            <b class="mono">{percent(slo.target)}</b>
            <p class="small">{slo.kind} over {slo.window_days} days</p>
        </Panel>
    </MetaRow>

    {const advice = $derived(slo.test_advice)}
    <div class="sections">
        <Panel title="Test advice" data-testid="slo-test-advice">
            <div class="advice">
                <p>
                    <Badge kind="advice" value={advice.band} label={bandText(advice.band)} />
                    <span data-testid="slo-advice-reason">{advice.reason}</span>
                </p>
                {#if tests}
                    {const next = $derived(testThisSli(slo.id, tests))}
                    <a
                        class="btn"
                        href={next.href}
                        target={next.external ? '_blank' : undefined}
                        rel={next.external ? 'noopener noreferrer' : undefined}
                    >
                        Test this SLI
                    </a>
                {/if}
            </div>
        </Panel>

        <Panel title="Tests of this SLO" scroll data-testid="slo-tests">
            {#if testsError}
                <State kind="error">Failed to load the tests of this SLO: {testsError}</State>
            {:else if !tests}
                <State kind="loading" height={120} />
            {:else if tests.length === 0}
                <State kind="empty">
                    No run named this SLO yet. Name it in an experiment objective with
                    <code>slo: {slo.id}</code>.
                    <a href={NAME_AN_SLO_URL} target="_blank" rel="noopener noreferrer">
                        How to name an SLO
                    </a>.
                </State>
            {:else}
                <p class="summary">
                    The runs that named this SLO, newest first: the band of its test advice when
                    each started, and the share of its error budget each burned.
                </p>
                <table class="data">
                    <caption class="sr-only">The runs that named this SLO, newest first</caption>
                    <thead>
                        <tr>
                            <th scope="col">Date</th>
                            <th scope="col">Experiment</th>
                            <th scope="col">Verdict</th>
                            <th scope="col">Band at start</th>
                            <th scope="col">Budget burned</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each testRows(tests) as row (row.id)}
                            <tr class="clickable" onclick={onRow(() => goto(row.href))}>
                                <th scope="row" class="mono">
                                    <a class="row-link" href={row.href}>{fmtTs(row.startedNs)}</a>
                                </th>
                                <td>{row.experiment}</td>
                                <td>
                                    {#if row.verdict}
                                        <Badge
                                            kind="verdict"
                                            value={row.verdict}
                                            label={row.verdictText}
                                        />
                                    {:else}
                                        {row.verdictText}
                                    {/if}
                                    <span class="dim">{row.status ?? ''}</span>
                                </td>
                                <td>
                                    {#if row.band}
                                        <Badge kind="advice" value={row.band} />
                                    {:else}
                                        —
                                    {/if}
                                </td>
                                <td class="mono">{row.burned}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </Panel>

        <Panel title="Days of the window" scroll>
            <p class="summary">
                {windowText(evaluation, slo.window_days)}: {evaluation.good} good of {evaluation.valid}
                valid events.
            </p>
            {#if detail.days.length === 0}
                <State kind="empty">
                    No day counted yet. The daemon counts each day after it ends.
                </State>
            {:else}
                <table class="data">
                    <caption class="sr-only">The good and valid events of each day</caption>
                    <thead>
                        <tr>
                            <th scope="col">Day</th>
                            <th scope="col">Good</th>
                            <th scope="col">Valid</th>
                            <th scope="col">SLI</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each detail.days as day (day.day)}
                            <tr>
                                <th scope="row" class="mono">{day.day}</th>
                                <td class="mono">{day.good}</td>
                                <td class="mono">{day.valid}</td>
                                <td class="mono">{percent(share(day.good, day.valid))}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </Panel>

        <Panel title="Burn-rate alerts" scroll>
            {#if detail.alerts.length === 0}
                <State kind="empty">
                    No alert. An alert warns early when the budget burns too fast.
                </State>
            {:else}
                <table class="data">
                    <caption class="sr-only">Each burn-rate alert of the SLO</caption>
                    <thead>
                        <tr>
                            <th scope="col">Alert</th>
                            <th scope="col">Windows</th>
                            <th scope="col">Fires at</th>
                            <th scope="col">Now</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each detail.alerts as alert (alert.name)}
                            <tr>
                                <th scope="row">{alert.name}</th>
                                <td class="mono">{alert.long} and {alert.short}</td>
                                <td class="mono">{burnText(alert.burn_rate)}</td>
                                <td>{alertText(alert)}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            {/if}
        </Panel>

        <Panel title="File">
            <pre class="mono file">{detail.yaml}</pre>
        </Panel>

        <Panel title="Versions" scroll>
            <table class="data">
                <caption class="sr-only">Every version of the SLO, newest first</caption>
                <thead>
                    <tr>
                        <th scope="col">Version</th>
                        <th scope="col">Status</th>
                        <th scope="col">Saved by</th>
                        <th scope="col">At</th>
                    </tr>
                </thead>
                <tbody>
                    {#each detail.versions as version (version.version)}
                        <tr>
                            <th scope="row" class="mono">{version.version}</th>
                            <td><Badge kind="slo" value={version.status} /></td>
                            <td>{version.saved_by}</td>
                            <td class="mono">{fmtTs(version.saved_at_ns)}</td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </Panel>
    </div>
{/if}

<style>
    .decide {
        display: flex;
        gap: var(--space-2);
        margin-left: auto;
    }
    .summary,
    .small {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .note,
    .summary {
        margin: 0 0 var(--space-3);
    }
    .warn {
        color: var(--warn);
    }
    .small {
        margin: var(--space-1) 0 0;
    }
    .sections {
        display: grid;
        gap: var(--space-4);
    }
    /* The band and its reason, and the way to a test beside them. */
    .advice {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--space-3);
    }
    .advice p {
        flex: 1 1 20rem;
        margin: 0;
    }
    .file {
        margin: 0;
        white-space: pre-wrap;
        font-size: var(--font-size-xs);
    }
</style>
