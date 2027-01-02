<script lang="ts">
    // A test for a person to read before a run: what it does, the button that
    // starts it, why, its steps and what it would hit. Who asked for it and its
    // text are for a reviewer, and open with a click. It is a draft that somebody made, or a suggested test that
    // nothing is kept of yet: the draft is made when its run is asked for.
    // Names in it come from outside and show as text.
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import { alertsHref } from '#lib/alerts.js';
    import { api, fmtAgo, fmtTs, shortId } from '#lib/api.js';
    import { dryRunBlocked, refusalWords, whoApproves } from '#lib/approval.js';
    import { draftedBy, draftHref, isCandidate, newRunHref, startText } from '#lib/drafts.js';
    import { draftOf } from '#lib/make-draft.js';
    import type { CandidateDetail, DraftDetail, DryRunResponse, MeResponse } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import MetaRow from '#lib/components/MetaRow.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import ScopeSummary from '#lib/components/ScopeSummary.svelte';
    import State from '#lib/components/State.svelte';
    import StatusBadge from '#lib/components/StatusBadge.svelte';
    import TargetDependants from '#lib/components/TargetDependants.svelte';

    const id = $derived(page.params.id ?? '');
    // Without one the page shows the version that was asked for last.
    const version = $derived(page.url.searchParams.get('version') ?? undefined);

    let test = $state<DraftDetail | CandidateDetail | null>(null);
    let error = $state<string | null>(null);
    // A dry run, which starts nothing: the planned blast radius, and whether
    // the run may start. It needs an operator: a viewer reads the words of
    // the draft alone.
    let dry = $state<DryRunResponse | null>(null);
    let dryFailed = $state(false);
    let me = $state<MeResponse | null>(null);
    let starting = $state(false);
    let startError = $state<string | null>(null);

    const draft = $derived(test && 'versions' in test ? test : null);
    const made = $derived(test && 'drafts' in test ? test.drafts : []);
    const summary = $derived(test?.reasons.summary);
    const scope = $derived(dry?.valid ? dry.plan.scope : null);
    const blocked = $derived(dryRunBlocked(dry));
    const mayStart = $derived(!!dry?.valid && dry.allowed && !blocked);
    // Its start is refused until the tool policy lists each of them.
    const notListed = $derived(test?.reads.some((read) => !read.listed) ?? false);
    const role = $derived(me && !me.auth_required ? 'admin' : me?.role);
    const reads = $derived(role === 'viewer');
    const approves = $derived(whoApproves(dry, role));
    const stops = $derived(
        dry?.valid ? (dry.refusals ?? []).filter((one) => one.stops !== 'approval') : [],
    );
    const rules = $derived(test?.reasons.why.map((why) => why.rule).join(', '));
    const ofAlerts = $derived(
        test?.reasons.why.some((why) => why.rule === 'alerted-without-test') ?? false,
    );

    $effect(() => {
        api.me()
            .then((answer) => (me = answer))
            .catch(() => (me = null));
    });

    /** Ask for the run that the dry run is of, by the rules of any run. */
    async function start() {
        if (!test || !dry?.valid || starting) return;
        starting = true;
        startError = null;
        try {
            const { registry_id } = draft ?? (await draftOf(test.candidate));
            const run = await api.startRun(
                registry_id,
                {},
                test.environment,
                test.target ?? undefined,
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
        test = null;
        error = null;
        dry = null;
        dryFailed = false;
        startError = null;
        void (async () => {
            try {
                const read = isCandidate(draftId)
                    ? await api.candidate(draftId)
                    : await api.draft(draftId, wanted);
                if (stale) return;
                test = read;
                const [place, target] = [read.environment, read.target ?? undefined];
                try {
                    const answer = await ('registry_id' in read
                        ? api.dryRun(read.registry_id, {}, place, target)
                        : api.dryRunOfCandidate(read.candidate, place, target));
                    if (!stale) dry = answer;
                } catch {
                    // The words of the test stay.
                    if (!stale) dryFailed = true;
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

{#snippet outcome(came: DraftDetail['came_of_it'])}
    <Panel
        title="What came of it"
        style="margin-bottom: var(--space-4)"
        data-testid="draft-outcome"
        scroll
    >
        <p>{came.says}</p>
        <table class="data">
            <thead>
                <tr><th>Run</th><th>State</th><th>Version</th><th>Asked for</th></tr>
            </thead>
            <tbody>
                {#each came.runs as run (run.run_id)}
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
        {#if came.risks.length > 0}
            <h3>Open risks that rest on these runs</h3>
            <ul>
                {#each came.risks as risk (risk.id)}
                    <li>{risk.title} <span class="hint mono">{risk.rule}</span></li>
                {/each}
            </ul>
        {/if}
    </Panel>
{/snippet}

{#if !test}
    <PageHeader title="Test" back={{ href: '/resilience', label: 'Resilience' }} />
    {#if error}
        <State kind="error" panel>{error}</State>
    {:else}
        <State kind="loading" height={320} />
    {/if}
{:else}
    <PageHeader
        title={summary?.does ?? test.name}
        back={draft
            ? { href: '/runs/new', label: 'new run' }
            : { href: '/resilience', label: 'Resilience' }}
        sub="in {test.environment}"
    >
        <Badge tone="neutral" label={draft ? 'draft' : 'suggested test'} />
    </PageHeader>

    {#if draft && draft.newest_version > draft.version}
        <div class="panel by" style="margin-bottom: var(--space-4)" data-testid="newer-version">
            <span>This is version {draft.version}. A newer version exists:</span>
            <a href={draftHref({ id: draft.id, version: draft.newest_version })}>
                version {draft.newest_version}
            </a>
        </div>
    {/if}

    <Panel style="margin-bottom: var(--space-4)" data-testid="draft-next">
        {#if summary}<p class="passes">{summary.passes}</p>{/if}
        {#if mayStart}
            <p data-testid="draft-start">
                <button class="primary" disabled={starting} onclick={start}>
                    {starting ? 'Asking…' : 'Start this test'}
                </button>
            </p>
            <p class="hint">{startText(dry, test.target)} {approves ?? ''}</p>
        {:else if reads}
            <p class="hint">Your role reads this test. An Operator can start it.</p>
        {:else if notListed}
            <State kind="error">This test cannot start yet.</State>
        {:else if dry && !dry.valid}
            <State kind="error">This test cannot start: {dry.error}</State>
        {:else if blocked}
            <State kind="error">This test cannot start now. {blocked.hint}</State>
        {:else if stops.length > 0}
            <State kind="error">
                This test cannot start now.
                {#each stops as stop, i (i)}
                    {const words = $derived(refusalWords(stop))}
                    {words.what}
                    {words.todo}
                    {words.detail ?? ''}
                {/each}
            </State>
        {:else if dryFailed}
            <State kind="error">
                Tumult could not check whether this test can start. Load the page again.
            </State>
        {/if}
        {#if startError}
            <State kind="error">Failed to start the run: {startError}</State>
        {/if}
        {#each test.reads as read (read.secret)}
            <p data-testid="draft-reads">{read.says} {read.what_to_do ?? ''}</p>
        {/each}
    </Panel>

    {#if made.length > 0}
        <Panel title="Made before" style="margin-bottom: var(--space-4)" data-testid="drafts-of-it">
            <ul>
                {#each made as one (one.id)}
                    <li>
                        <a href="/drafts/{encodeURIComponent(one.id)}">A draft of this test</a>.
                        {one.says}
                    </li>
                {/each}
            </ul>
        </Panel>
    {/if}

    {#if draft && draft.came_of_it.runs.length > 0}
        {@render outcome(draft.came_of_it)}
    {/if}

    <Panel title="Why this test" style="margin-bottom: var(--space-4)" data-testid="draft-why">
        <ul>
            {#each test.reasons.why as why, i (i)}<li>{why.says}</li>{/each}
        </ul>
        {#if ofAlerts && test.target}
            <a href={alertsHref(test.target, test.environment)}>see the alerts</a>
        {/if}
    </Panel>

    {#if summary}
        <Panel
            title="What it does, step by step"
            style="margin-bottom: var(--space-4)"
            data-testid="draft-steps"
        >
            <ol>
                {#each summary.steps as step, i (i)}<li>{step}</li>{/each}
            </ol>
        </Panel>
    {/if}

    <Panel title="Planned blast radius" style="margin-bottom: var(--space-4)">
        {#if scope}
            <ScopeSummary {scope} />
        {:else}
            <p>{test.reasons.blast_radius}</p>
            {#if test.target}<TargetDependants targets={[test.target]} />{/if}
        {/if}
    </Panel>

    <MetaRow>
        <Panel variant="meta" title="Environment"><b>{test.environment}</b></Panel>
        <Panel variant="meta" title="Target"><b>{test.target ?? '—'}</b></Panel>
        <Panel variant="meta" title="Risk tier">
            <b>{test.tier ?? '—'}{test.bound ? ' · bound' : ''}</b>
        </Panel>
        <Panel variant="meta" title="Version">
            <b>{draft ? `${draft.version} (${fmtAgo(draft.drafted_at_ns)})` : 'not kept yet'}</b>
        </Panel>
    </MetaRow>

    <Panel style="margin-bottom: var(--space-4)">
        <details data-testid="for-a-reviewer">
            <summary>
                <h2>For a reviewer</h2>
                <span class="hint">
                    {draft ? 'who asked for it, what' : 'what'} it sets, and the whole file
                </span>
            </summary>
            {#if draft}
                <div class="by" data-testid="drafted-by">
                    <b>{draftedBy(draft)}</b>
                    {#if draft.client}
                        <span class="hint">
                            The agent calls itself “{draft.client}”. Nothing checks that name.
                        </span>
                    {/if}
                </div>
                <p>
                    <span class="mono">{draft.id}</span>
                    {#if draft.came_of_it.runs.length === 0}<br />{draft.came_of_it.says}{/if}
                </p>
            {/if}
            <p>What a run that passes shows: {test.reasons.proves.hypothesis}</p>
            <p class="hint">Rules that suggest it: <span class="mono">{rules}</span></p>

            <h3>What it sets</h3>
            <div class="wide">
                <table class="data" data-testid="draft-values">
                    <thead>
                        <tr><th>Argument</th><th>Value</th><th>Where it came from</th></tr>
                    </thead>
                    <tbody>
                        {#each test.reasons.fault.arguments as argument (argument.name)}
                            <tr>
                                <td class="mono">{argument.name}</td>
                                <td class="mono">{argument.value}</td>
                                <td>{argument.source}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            </div>

            <h3>The experiment</h3>
            <pre class="mono wide" data-testid="draft-text">{test.definition_toon}</pre>
            {#if draft}<a href={newRunHref(draft)}>open it in New run →</a>{/if}
        </details>
    </Panel>

    {#if draft}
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
                Each version is another text with another hash. An approval of one is none of the
                next.
            </p>
        </Panel>
    {/if}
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
    .passes {
        font-size: var(--font-size-md);
    }
    .hint {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    summary {
        cursor: pointer;
    }
    summary h2 {
        display: inline;
        margin-right: var(--space-2);
    }
    details[open] > summary {
        margin-bottom: var(--space-3);
    }
    details h3 {
        margin: var(--space-4) 0 var(--space-2);
    }
    /* A long line scrolls in its own box, and the page does not. */
    .wide {
        overflow-x: auto;
    }
    pre {
        margin: 0;
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
    }
</style>
