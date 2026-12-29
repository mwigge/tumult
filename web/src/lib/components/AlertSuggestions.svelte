<script lang="ts">
    // The tests that the alerts and the incidents of other tools lead to, each
    // in two lines: what the test does, and when it passes. Its page has the
    // rest. A person can put a suggestion away with a reason.
    import { onMount, tick } from 'svelte';
    import {
        ALERT_TESTS_GUIDE_URL,
        alertsHref,
        cameText,
        NO_SUGGESTIONS,
        openText,
    } from '#lib/alerts.js';
    import { api, fmtAgo } from '#lib/api.js';
    import { testHref } from '#lib/drafts.js';
    import { incidentHref } from '#lib/incidents.js';
    import { errorText } from '#lib/manual.js';
    import type { AlertSuggestion, AlertSuggestions } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    let {
        canAct,
        authOpen,
    }: {
        /** The reader may put a suggestion away. */
        canAct: boolean;
        /** Sign-in is off, so a person gives their name. */
        authOpen: boolean;
    } = $props();

    let list = $state<AlertSuggestions | null>(null);
    let error = $state<string | null>(null);
    let busy = $state<string | null>(null);
    let failed = $state<{ id: string; why: string } | null>(null);
    let puttingAway = $state<string | null>(null);
    let reason = $state('');
    let actor = $state('');
    let showPutAway = $state(false);

    async function load() {
        try {
            list = await api.alertSuggestions();
            error = null;
        } catch (e) {
            error = errorText(e);
        }
    }

    onMount(async () => {
        await load();
        // The page Alerts links to one suggestion, which is here only now.
        await tick();
        const id = decodeURIComponent(location.hash.slice(1));
        if (id) document.getElementById(id)?.scrollIntoView({ block: 'center' });
    });

    /** Do `work` for the suggestion `id`, one at a time. */
    async function act(id: string, work: () => Promise<void>) {
        if (busy) return;
        busy = id;
        failed = null;
        try {
            await work();
        } catch (e) {
            failed = { id, why: errorText(e) };
        } finally {
            busy = null;
        }
    }

    const putAway = (one: AlertSuggestion) =>
        act(one.id, async () => {
            await api.putSuggestionAway(one.id, reason, authOpen ? actor : undefined);
            puttingAway = null;
            await load();
        });

    function askReason(one: AlertSuggestion) {
        puttingAway = one.id;
        reason = '';
        failed = null;
    }
</script>

<Panel
    tag="section"
    title="Suggested tests from alerts and incidents"
    style="margin-bottom: var(--space-4)"
    data-testid="alert-suggestions"
>
    {#if error}
        <State kind="error">Failed to load the suggestions: {error}</State>
    {:else if !list}
        <State kind="loading">Reading the alerts…</State>
    {:else}
        {#if list.suggestions.length === 0}
            <State kind="empty" action={{ href: '/alerts', label: 'See the alerts' }}>
                {NO_SUGGESTIONS}
                {#if list.without_a_test > 0}
                    The page Alerts says for each alert why there is no test, and what to do.
                {/if}
            </State>
        {/if}
        <ul>
            {#each list.suggestions as one (one.id)}
                <li id={one.id}>
                    {#if one.test}
                        {const { candidate, summary } = $derived(one.test)}
                        <p class="title">
                            <b>{summary.does}</b>
                            {#if openText(one.alerts)}
                                <Badge tone="fail" label={openText(one.alerts)} />
                            {/if}
                        </p>
                        <p>
                            {summary.passes}
                            <span class="dim">
                                Suggested by
                                {#if one.alerts.alerts > 0}
                                    <a href={alertsHref(one.service, one.environment)}>
                                        {cameText(one.alerts, one.environment)}
                                    </a>.
                                {:else}
                                    {cameText(one.alerts, one.environment)}.
                                {/if}
                                {#each one.alerts.incidents_named as { owner, reference } (`${owner} ${reference}`)}
                                    <a class="mono incident" href={incidentHref(owner, reference)}>
                                        {reference}
                                    </a>
                                {/each}
                            </span>
                        </p>
                        {#if one.came_back && one.put_away}
                            <p class="dim" data-testid="came-back">
                                {one.put_away.actor} put it away {fmtAgo(one.put_away.at_ns)} ({one
                                    .put_away.reason}). Then it happened again.
                            </p>
                        {/if}
                        <p class="actions">
                            <a class="btn primary" href={testHref(candidate)}>See the test</a>
                            {#if canAct}
                                <button class="btn" onclick={() => askReason(one)}>Put away</button>
                            {/if}
                        </p>
                    {/if}
                    {#if puttingAway === one.id}
                        <form
                            onsubmit={(event) => {
                                event.preventDefault();
                                void putAway(one);
                            }}
                        >
                            <input
                                aria-label="Reason"
                                placeholder="why you do not need this test"
                                bind:value={reason}
                                required
                                maxlength="500"
                            />
                            {#if authOpen}
                                <input
                                    aria-label="Your name"
                                    placeholder="your name"
                                    bind:value={actor}
                                    required
                                />
                            {/if}
                            <button type="submit" class="btn" disabled={busy !== null}>
                                Put it away
                            </button>
                            <button type="button" class="btn" onclick={() => (puttingAway = null)}>
                                Cancel
                            </button>
                            <span class="dim"> It comes back when it happens again. </span>
                        </form>
                    {/if}
                    {#if failed?.id === one.id}
                        <State kind="error">{failed.why}</State>
                    {/if}
                </li>
            {/each}
        </ul>
        {#if list.total > list.suggestions.length}
            <p class="dim">
                The {list.suggestions.length} newest of {list.total}. Answer these, and the others
                follow.
            </p>
        {/if}
        {#if list.put_away.length > 0}
            <button
                class="btn"
                aria-expanded={showPutAway}
                onclick={() => (showPutAway = !showPutAway)}
            >
                {list.put_away.length} put away
            </button>
            {#if showPutAway}
                <ul data-testid="put-away">
                    {#each list.put_away as one (one.id)}
                        <li id={one.id}>
                            <b class="mono">{one.service}</b> in {one.environment}: {one.says}
                            {#if one.put_away}
                                <p class="dim">
                                    {one.put_away.actor}, {fmtAgo(one.put_away.at_ns)}:
                                    {one.put_away.reason}
                                </p>
                            {/if}
                        </li>
                    {/each}
                </ul>
            {/if}
        {/if}
        <p class="dim">
            A suggestion never starts by itself. A person starts the test, or makes a schedule for
            it. <a href={ALERT_TESTS_GUIDE_URL}> From an alert to a test </a>
        </p>
    {/if}
</Panel>

<style>
    ul {
        list-style: none;
        margin: 0;
        padding: 0;
    }
    li {
        padding: var(--space-3) 0;
        border-bottom: var(--border-width-sm) solid var(--border);
        overflow-wrap: anywhere;
    }
    p {
        margin: 0 0 var(--space-1);
    }
    .dim {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .incident {
        margin-right: var(--space-2);
    }
    form {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2);
        align-items: center;
        margin-top: var(--space-2);
    }
</style>
