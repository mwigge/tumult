<script lang="ts">
    // A draft of an experiment, for a person to read before a run: who asked
    // for it, why the fault is worth a run, what it would hit, its text, and
    // what comes next. Names in it come from outside and show as text.
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { alertsHref } from '#lib/alerts.js';
    import { api, fmtAgo, fmtTs, shortId } from '#lib/api.js';
    import { dryRunBlocked, whoApproves } from '#lib/approval.js';
    import { draftedBy, draftHref, newRunHref } from '#lib/drafts.js';
    import type { DraftDetail, DryRunResponse, MeResponse } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import MetaRow from '#lib/components/MetaRow.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import ScopeSummary from '#lib/components/ScopeSummary.svelte';
    import State from '#lib/components/State.svelte';
    import StatusBadge from '#lib/components/StatusBadge.svelte';

    const id = $derived(page.params.id ?? '');
    // Without one the page shows the version that was asked for last.
    const version = $derived(page.url.searchParams.get('version') ?? undefined);

    let draft = $state<DraftDetail | null>(null);
    let error = $state<string | null>(null);
    // A dry run, which starts nothing: the planned blast radius, and whether
    // the run may start. It needs an operator: a viewer reads the words of
    // the draft alone.
    let dry = $state<DryRunResponse | null>(null);
    let me = $state<MeResponse | null>(null);
    let starting = $state(false);
    let startError = $state<string | null>(null);

    const scope = $derived(dry?.valid ? dry.plan.scope : null);
    const mayStart = $derived(!!dry?.valid && dry.allowed && !dryRunBlocked(dry));
    const role = $derived(me && !me.auth_required ? 'admin' : me?.role);
    const approves = $derived(whoApproves(dry, role));
    const ofAlerts = $derived(
        draft?.reasons.why.some((why) => why.rule === 'alerted-without-test') ?? false,
    );

    $effect(() => {
        api.me()
            .then((answer) => (me = answer))
            .catch(() => (me = null));
    });

    /** Ask for the run that the dry run is of, by the rules of any run. */
    async function start() {
        if (!draft || !dry?.valid || starting) return;
        starting = true;
        startError = null;
        try {
            const run = await api.startRun(
                draft.registry_id,
                {},
                draft.environment,
                draft.target ?? undefined,
                dry.execution_hash,
            );
            const waits = run.state === 'pending_approval' ? `?awaiting=${run.tier ?? ''}` : '';
            await goto(`/runs/${run.run_id}${waits}`);
        } catch (e) {
            startError = String(e);
        } finally {
            starting = false;
        }
    }

    $effect(() => {
        const draftId = id;
        const wanted = version;
        let stale = false;
        draft = null;
        error = null;
        dry = null;
        startError = null;
        void (async () => {
            try {
                const read = await api.draft(draftId, wanted);
                if (stale) return;
                draft = read;
                try {
                    const answer = await api.dryRun(
                        read.registry_id,
                        {},
                        read.environment,
                        read.target ?? undefined,
                    );
                    if (!stale) dry = answer;
                } catch {
                    // The words of the draft stay.
                }
            } catch (e) {
                if (!stale) error = String(e);
            }
        })();
        return () => {
            stale = true;
        };
    });
</script>

{#if !draft}
    <PageHeader title="Draft" back={{ href: '/runs/new', label: 'new run' }} />
    {#if error}
        <State kind="error" panel>{error}</State>
    {:else}
        <State kind="loading" height={320} />
    {/if}
{:else}
    <PageHeader title={draft.name} back={{ href: '/runs/new', label: 'new run' }}>
        <Badge tone="neutral" label="draft" />
        <span class="sub mono">{draft.id}</span>
    </PageHeader>

    <div class="panel by" style="margin-bottom: var(--space-4)" data-testid="drafted-by">
        <b>{draftedBy(draft)}</b>
        {#if draft.client}
            <span class="hint">
                The agent calls itself “{draft.client}”. Nothing checks that name.
            </span>
        {/if}
    </div>

    {#if draft.newest_version > draft.version}
        <div class="panel by" style="margin-bottom: var(--space-4)" data-testid="newer-version">
            <span>This is version {draft.version}. A newer version exists:</span>
            <a href={draftHref({ id: draft.id, version: draft.newest_version })}>
                version {draft.newest_version}
            </a>
        </div>
    {/if}

    <MetaRow>
        <Panel variant="meta" title="Environment"><b>{draft.environment}</b></Panel>
        <Panel variant="meta" title="Target"><b>{draft.target ?? '—'}</b></Panel>
        <Panel variant="meta" title="Risk tier">
            <b>{draft.tier ?? '—'}{draft.bound ? ' · bound' : ''}</b>
        </Panel>
        <Panel variant="meta" title="Version">
            <b>{draft.version} ({fmtAgo(draft.drafted_at_ns)})</b>
        </Panel>
    </MetaRow>

    <Panel title="What comes next" style="margin-bottom: var(--space-4)" data-testid="draft-next">
        <ol>
            {#each draft.next as step, i (i)}<li>{step}</li>{/each}
        </ol>
        {#if mayStart}
            <p data-testid="draft-start">
                <button class="primary" disabled={starting} onclick={start}>
                    {starting ? 'Asking…' : 'Start this test'}
                </button>
                {#if approves}<span class="hint">{approves}</span>{/if}
            </p>
        {/if}
        {#if startError}
            <State kind="error">Failed to start the run: {startError}</State>
        {/if}
        <a href={newRunHref(draft)}>open it in New run →</a>
    </Panel>

    <Panel
        title="What came of it"
        style="margin-bottom: var(--space-4)"
        data-testid="draft-outcome"
        scroll
    >
        <p>{draft.came_of_it.says}</p>
        {#if draft.came_of_it.runs.length > 0}
            <table class="data">
                <thead>
                    <tr><th>Run</th><th>State</th><th>Version</th><th>Asked for</th></tr>
                </thead>
                <tbody>
                    {#each draft.came_of_it.runs as run (run.run_id)}
                        <tr>
                            <td class="mono">
                                <a href="/runs/{run.run_id}">{shortId(run.run_id)}</a>
                            </td>
                            <td><StatusBadge status={run.state} /></td>
                            <td>{run.version}</td>
                            <td title={fmtTs(run.queued_at_ns)}>{fmtAgo(run.queued_at_ns)}</td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
        {#if draft.came_of_it.risks.length > 0}
            <h3>Open risks that rest on these runs</h3>
            <ul>
                {#each draft.came_of_it.risks as risk (risk.id)}
                    <li>{risk.title} <span class="hint mono">{risk.rule}</span></li>
                {/each}
            </ul>
        {/if}
    </Panel>

    <Panel title="Why this test" style="margin-bottom: var(--space-4)" data-testid="draft-why">
        <ul>
            {#each draft.reasons.why as why, i (i)}
                <li>{why.says} <span class="hint mono">{why.rule}</span></li>
            {/each}
        </ul>
        <p>{draft.reasons.proves.hypothesis}</p>
        {#if ofAlerts && draft.target}
            <a href={alertsHref(draft.target, draft.environment)}>see the alerts</a>
        {/if}
    </Panel>

    <Panel title="Planned blast radius" style="margin-bottom: var(--space-4)">
        {#if scope}
            <ScopeSummary {scope} />
        {:else}
            <p>{draft.reasons.blast_radius}</p>
        {/if}
    </Panel>

    <Panel title="What it sets" style="margin-bottom: var(--space-4)" scroll>
        <table class="data" data-testid="draft-values">
            <thead>
                <tr><th>Argument</th><th>Value</th><th>Where it came from</th></tr>
            </thead>
            <tbody>
                {#each draft.reasons.fault.arguments as argument (argument.name)}
                    <tr>
                        <td class="mono">{argument.name}</td>
                        <td class="mono">{argument.value}</td>
                        <td>{argument.source}</td>
                    </tr>
                {/each}
            </tbody>
        </table>
    </Panel>

    <Panel title="The experiment" style="margin-bottom: var(--space-4)" scroll>
        <pre class="mono" data-testid="draft-text">{draft.definition_toon}</pre>
    </Panel>

    <Panel title="Versions" scroll>
        <table class="data">
            <thead>
                <tr><th>Version</th><th>Hash</th><th>Definition</th><th>Drafted</th></tr>
            </thead>
            <tbody>
                {#each draft.versions as version (version.version)}
                    <tr>
                        <td>
                            <a href={draftHref({ id: draft.id, version: version.version })}>
                                {version.version}
                            </a>
                        </td>
                        <td class="mono" title={version.content_hash}>
                            {shortId(version.content_hash)}
                        </td>
                        <td class="mono">{version.registry_id}</td>
                        <td title={fmtTs(version.drafted_at_ns)}>
                            {fmtAgo(version.drafted_at_ns)}
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
        <p class="hint">
            Each version is another text with another hash. An approval of one is none of the next.
        </p>
    </Panel>
{/if}

<style>
    .by {
        display: flex;
        align-items: baseline;
        gap: var(--space-3);
        flex-wrap: wrap;
    }
    ol,
    ul {
        margin: 0 0 var(--space-2);
        padding-left: var(--space-5);
        line-height: var(--line-height-body);
    }
    .hint {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    pre {
        margin: 0;
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
    }
</style>
