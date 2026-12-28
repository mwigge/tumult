<script lang="ts">
    // The tests that the alerts and the incidents of other tools lead to: what came in, what
    // the test does and what it shows. A person makes the draft, or puts the
    // suggestion away with a reason. The names of the alerts are text of
    // others, and stay text.
    import { onMount, tick } from 'svelte';
    import { goto } from '$app/navigation';
    import {
        ALERT_TESTS_GUIDE_URL,
        alertsHref,
        cameText,
        namesText,
        NO_SUGGESTIONS,
    } from '#lib/alerts.js';
    import { api, fmtAgo } from '#lib/api.js';
    import { draftOf } from '#lib/make-draft.js';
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
        /** The reader may make a draft and put a suggestion away. */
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

    const make = (one: AlertSuggestion, candidate: string) =>
        act(one.id, async () => goto(await draftOf(candidate)));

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
                    <p class="title">
                        <b class="mono">{one.service}</b> in {one.environment}: {one.says}
                        {#if one.alerts.open + one.alerts.open_incidents > 0}
                            <Badge
                                tone="fail"
                                label="{one.alerts.open + one.alerts.open_incidents} open"
                            />
                        {/if}
                    </p>
                    <p class="dim">
                        {#if one.alerts.alerts > 0}
                            <a href={alertsHref(one.service, one.environment)}>
                                {cameText(one.alerts)}
                            </a>:
                            {namesText(one.alerts)}
                        {:else}
                            {cameText(one.alerts)}:
                        {/if}
                        {#each one.alerts.incidents_named as incident (`${incident.owner} ${incident.reference}`)}
                            <a
                                class="mono incident"
                                href={incidentHref(incident.owner, incident.reference)}
                            >
                                {incident.reference}
                            </a>
                        {/each}
                    </p>
                    {#if one.came_back && one.put_away}
                        <p class="dim" data-testid="came-back">
                            {one.put_away.actor} put this away {fmtAgo(one.put_away.at_ns)} ({one
                                .put_away.reason}). {one.alerts.incidents === 0
                                ? 'The alert fired again after that.'
                                : 'It happened again after that.'}
                        </p>
                    {/if}
                    {#if one.test}
                        {@const test = one.test}
                        <p>The test {test.does}. It repeats the symptom, not the cause.</p>
                        <p class="dim">What it shows when it passes: {test.shows}</p>
                        {#if canAct}
                            <p class="actions">
                                <button
                                    class="primary"
                                    disabled={busy !== null}
                                    onclick={() => make(one, test.candidate)}
                                >
                                    {busy === one.id && puttingAway !== one.id
                                        ? 'Making it…'
                                        : 'Make this test'}
                                </button>
                                <button class="btn" onclick={() => askReason(one)}>Put away</button>
                            </p>
                        {/if}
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
                            <span class="dim">
                                {one.alerts.incidents === 0
                                    ? 'It comes back when the alert fires again.'
                                    : 'It comes back when it happens again.'}
                            </span>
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
            Tumult never starts one by itself. <a href={ALERT_TESTS_GUIDE_URL}>
                From an alert to a test
            </a>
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
