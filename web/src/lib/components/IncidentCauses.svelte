<script lang="ts">
    // What went wrong in an incident, and which test is missing. An Operator
    // has the post-mortem read, the one that Tumult keeps or a pasted one, and
    // the words of a fixed table propose what it may say. Nothing counts
    // before a person confirms it, and a pasted text is not kept. The
    // sentences come from that text and stay text. Until a person confirms
    // something, the title of an incident of a tool says which test is missing.
    import { api, fmtTs } from '#lib/api.js';
    import { CAUSES_GUIDE_URL, foundText, proposedNote } from '#lib/causes.js';
    import { testHref } from '#lib/drafts.js';
    import { when } from '#lib/incidents.js';
    import type {
        CauseProposal,
        CausesRead,
        IncidentCauses,
        IncidentLink,
        ToolIncident,
    } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import Panel from './Panel.svelte';
    import State from './State.svelte';
    import ToolIncidentTest from './ToolIncidentTest.svelte';

    let {
        lei,
        reference,
        links,
        canChange,
        ofATool,
    }: {
        lei: string;
        reference: string;
        /** The links of the incident: a service that is added has its own tests. */
        links: readonly IncidentLink[];
        canChange: boolean;
        /** The incident, when a connector read it from a tool. */
        ofATool?: ToolIncident;
    } = $props();

    let known = $state<IncidentCauses | null>(null);
    let error = $state<string | null>(null);
    let text = $state('');
    let read = $state<CausesRead | null>(null);
    let byHand = $state('');
    let busy = $state(false);
    let said = $state<string | null>(null);

    $effect(() => {
        const [at, of] = [lei, reference];
        void links;
        let cancelled = false;
        error = null;
        api.incidentCauses(at, of)
            .then((answer) => !cancelled && (known = answer))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    /** Do `change`, then read the causes again. */
    async function act(change: () => Promise<void>) {
        busy = true;
        said = null;
        try {
            await change();
            known = await api.incidentCauses(lei, reference);
        } catch (e) {
            said = e instanceof Error ? e.message : String(e);
        } finally {
            busy = false;
        }
    }

    const readText = (pasted?: string) =>
        act(async () => {
            read = await api.readCauses(lei, reference, pasted);
            text = '';
        });

    const confirm = (proposal: CauseProposal) =>
        act(async () => {
            const { symptom, words } = proposal;
            const text_sha256 = read?.text_sha256;
            await api.confirmCause(lei, reference, { symptom, words, text_sha256 });
        });

    const nameByHand = () =>
        act(async () => {
            await api.confirmCause(lei, reference, { symptom: byHand });
            byHand = '';
        });

    const takeBack = (symptom: string) =>
        act(async () => {
            await api.withdrawCause(lei, reference, symptom);
        });

    const confirmed = $derived(new Set(known?.causes.map((cause) => cause.symptom)));
    const open = $derived(read?.proposals.filter((one) => !confirmed.has(one.symptom)) ?? []);
    const takenBack = $derived(ofATool?.status === 'withdrawn');
    const byItsTitle = $derived(
        ofATool && (known?.no_test || known?.causes.length === 0) ? ofATool.test : null,
    );
    const nameable = $derived(known?.symptoms.filter((one) => !confirmed.has(one.symptom)) ?? []);
</script>

<Panel title="What went wrong, and the missing test" tag="section" data-testid="causes">
    {#if error}
        <State kind="error">Failed to load the causes: {error}</State>
    {:else if known}
        <ul>
            {#each known.causes as cause (cause.symptom)}
                <li data-testid="cause">
                    <strong>{cause.says ?? cause.symptom}</strong>
                    <span class="dim">
                        confirmed by {cause.confirmed_by}, {when(cause.confirmed_at)}
                    </span>
                    {#if canChange}
                        <button
                            class="btn"
                            type="button"
                            disabled={busy}
                            aria-label={`Take back: ${cause.says ?? cause.symptom}`}
                            onclick={() => takeBack(cause.symptom)}
                        >
                            Take back
                        </button>
                    {/if}
                </li>
            {:else}
                <li class="dim">Nobody confirmed a cause yet.</li>
            {/each}
        </ul>
        {#if known.causes.length > 0 && known.services.length === 0 && !known.no_test}
            <p data-testid="no-service">
                Link the service of this incident above, and Tumult says which test is missing.
            </p>
        {/if}
        {#if byItsTitle}
            <h3>{byItsTitle.can_make ? 'The missing test, by the title' : 'No test'}</h3>
            <ToolIncidentTest test={byItsTitle} />
        {/if}
        {#if known.tests.length > 0}
            <h3>Tests</h3>
            {#if ofATool?.status === 'open'}
                <p class="dim" data-testid="not-over">
                    The incident is still open. A test counts when it runs after the end.
                </p>
            {/if}
            <ul>
                {#each known.tests as test (`${test.service} ${test.symptom}`)}
                    <li data-testid="cause-test">
                        {#if test.state === 'tested'}
                            <Badge tone="ok" label="tested" />
                            {test.service}: a run did a test of this since the incident, on {fmtTs(
                                test.at_ns,
                            )}.
                        {:else if test.state === 'missing'}
                            <Badge tone="warn" label="test missing" />
                            No test shows how {test.service} copes when {test.says}.
                            {#each test.tests as one (one.candidate)}
                                <p>
                                    <b>{one.summary.does}</b> in {one.environment}. {one.summary
                                        .passes}
                                </p>
                                <p>
                                    <a class="btn primary" href={testHref(one.candidate)}>
                                        See the test
                                    </a>
                                </p>
                            {/each}
                        {:else if test.state === 'run_again'}
                            <Badge tone="warn" label="test missing" />
                            No run since the incident shows how {test.service} copes when {test.says}.
                            <p class="dim">
                                A test of this was there before the incident was over. Run it again:
                                <a href={`/experiments?target=${encodeURIComponent(test.service)}`}>
                                    Experiments of {test.service}
                                </a>
                            </p>
                        {:else}
                            <Badge tone="neutral" label="no test" />
                            {test.service}: {test.why_not}
                            <p class="dim">{test.what_to_do}</p>
                        {/if}
                    </li>
                {/each}
            </ul>
        {/if}
        {#if canChange && !takenBack}
            {#if read}
                <h3>{foundText(read, open.length)}</h3>
                <ul>
                    {#each open as proposal (proposal.symptom)}
                        <li data-testid="proposal">
                            <strong>{proposal.says}</strong>
                            <button
                                class="btn"
                                type="button"
                                disabled={busy}
                                aria-label={`Confirm: ${proposal.says}`}
                                onclick={() => confirm(proposal)}
                            >
                                Yes, that happened
                            </button>
                            <blockquote>{proposal.sentence}</blockquote>
                            <p class="dim">{proposedNote(proposal)}</p>
                        </li>
                    {/each}
                </ul>
            {/if}
            {#if !ofATool?.post_mortem}
                <form
                    onsubmit={(e) => {
                        e.preventDefault();
                        readText(text);
                    }}
                >
                    <label>
                        Post-mortem
                        <textarea
                            rows="5"
                            bind:value={text}
                            placeholder="Paste the text that says what went wrong"></textarea>
                    </label>
                    <p class="dim">
                        Tumult looks for words it knows and asks you. The text is not kept, and no
                        language model reads it. <a href={CAUSES_GUIDE_URL}>How it works</a>
                    </p>
                    <button class="primary" type="submit" disabled={busy || !text.trim()}>
                        Read the text
                    </button>
                </form>
            {:else if !read}
                <div class="read">
                    <p class="dim">
                        Tumult looks for words it knows in the post-mortem below and asks you. No
                        language model reads it. <a href={CAUSES_GUIDE_URL}>How it works</a>
                    </p>
                    <button
                        class="primary"
                        type="button"
                        disabled={busy}
                        onclick={() => readText()}
                    >
                        Read the post-mortem
                    </button>
                </div>
            {/if}
            <form
                class="by-hand"
                onsubmit={(e) => {
                    e.preventDefault();
                    nameByHand();
                }}
            >
                <label>
                    Or name it yourself
                    <select bind:value={byHand}>
                        <option value="">what the service did</option>
                        {#each nameable as one (one.symptom)}
                            <option value={one.symptom}>{one.says}</option>
                        {/each}
                    </select>
                </label>
                <button class="btn" type="submit" disabled={busy || byHand === ''}>Confirm</button>
            </form>
        {/if}
        {#if said}<p role="alert" data-testid="causes-said">{said}</p>{/if}
    {/if}
</Panel>

<style>
    ul {
        margin: 0;
        padding: 0;
        list-style: none;
        display: grid;
        gap: var(--space-3);
        font-size: var(--font-size-xs);
    }
    h3 {
        margin: var(--space-4) 0 var(--space-2);
        font-size: var(--font-size-xs);
    }
    p {
        margin: var(--space-1) 0 0;
        font-size: var(--font-size-xs);
    }
    blockquote {
        margin: var(--space-1) 0 0;
        padding-left: var(--space-3);
        border-left: var(--border-width-md) solid var(--border);
        overflow-wrap: anywhere;
    }
    form,
    .read {
        margin-top: var(--space-4);
    }
    a.btn {
        display: inline-block;
    }
    label {
        display: flex;
        flex-direction: column;
        gap: var(--space-1);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    form > button,
    .read > button {
        margin-top: var(--space-2);
    }
    .by-hand {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2) var(--space-3);
        align-items: end;
    }
</style>
