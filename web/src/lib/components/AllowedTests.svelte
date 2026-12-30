<script lang="ts">
    // The tests that an admin allowed: where each may run, who allowed it and
    // when, and Remove for an admin. It is a part of the page Approvals.
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtTs } from '#lib/api.js';
    import { allowedBy, withValues } from '#lib/allowed.js';
    import type { AllowedTest, AllowedTests } from '#lib/types.js';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    let list = $state<AllowedTests | null>(null);
    let error = $state<string | null>(null);
    let rowError = $state<string | null>(null);
    let busy = $state(false);
    // The first click on Remove asks, the second one removes.
    let asksId = $state<string | null>(null);
    let section = $state<HTMLElement>();

    async function load() {
        try {
            list = await api.allowedTests();
            error = null;
        } catch (e) {
            error = String(e);
        }
    }

    onMount(async () => {
        await load();
        // The browser looked for the place before the list was there.
        if (location.hash === '#allowed-tests') section?.scrollIntoView();
    });

    async function remove(test: AllowedTest) {
        if (busy || !test.id) return;
        if (asksId !== test.id) {
            asksId = test.id;
            return;
        }
        busy = true;
        rowError = null;
        try {
            await api.disallowTest(test.id);
        } catch (e) {
            rowError = String(e);
        } finally {
            asksId = null;
            busy = false;
            await load();
        }
    }
</script>

<div id="allowed-tests" bind:this={section} style="margin-top: var(--space-4)">
    <Panel title="Allowed tests" scroll data-testid="allowed-tests">
        <p class="hint">
            An admin allowed each of these tests in one environment. Outside production a run of one
            starts at once, when the test undoes its fault or the fault ends by itself. In
            production another admin approves each run. Remove a test, and its next run waits for an
            admin again. A run that is in the queue then fails, and a user who may use only some
            environments cannot start it.
        </p>
        {#if list?.how_to_start_alone}<p>{list.how_to_start_alone}</p>{/if}
        {#if list?.kept_by_operator}
            <p class="hint">
                The operator of this server keeps this list in a file. To change it, ask them.
            </p>
        {/if}
        {#if error}
            <State kind="error">The list of allowed tests did not load: {error}</State>
        {:else if !list}
            <State kind="loading" height={60} />
        {:else if list.bindings.length === 0}
            <State kind="empty">
                No test is allowed yet. Make a dry run in <a href="/runs/new">New run</a>. It says
                what an admin can allow there, and what that changes.
            </State>
        {:else}
            <table class="data">
                <thead>
                    <tr>
                        <th>Test</th><th>Environment</th><th>Target</th><th>Allowed by</th>
                        <th>When</th>
                        {#if list.you_may_change}<th></th>{/if}
                    </tr>
                </thead>
                <tbody>
                    {#each list.bindings as test, i (i)}
                        {const values = $derived(withValues(test))}
                        {const which = $derived(
                            [test.name, 'in', test.env, values].filter(Boolean).join(' '),
                        )}
                        <tr>
                            <td>
                                {#if test.name && test.registry_id}
                                    <a href="/runs/new?registry_id={test.registry_id}">
                                        {test.name}
                                    </a>
                                {:else}
                                    not named in the file
                                {/if}
                                {#if values}<div class="hint values">{values}</div>{/if}
                            </td>
                            <td>{test.env}</td>
                            <td>{test.target ?? '—'}</td>
                            <td>{allowedBy(test)}</td>
                            <td title={test.bound_at_ns ? fmtTs(test.bound_at_ns) : undefined}>
                                {test.bound_at_ns ? fmtAgo(test.bound_at_ns) : '—'}
                            </td>
                            {#if list.you_may_change}
                                <td>
                                    {#if test.id}
                                        <button
                                            class="btn danger"
                                            aria-label={asksId === test.id
                                                ? `Confirm: remove ${which}`
                                                : `Remove ${which}`}
                                            disabled={busy}
                                            onclick={() => remove(test)}
                                        >
                                            {asksId === test.id ? 'Confirm?' : 'Remove'}
                                        </button>
                                    {/if}
                                </td>
                            {/if}
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
        {#if rowError}<State kind="error">{rowError}</State>{/if}
    </Panel>
</div>

<style>
    .values {
        /* A value is as long as its author made it. */
        overflow-wrap: anywhere;
    }
</style>
