<script lang="ts">
    // The services that are expected to pass their limit in the next seven
    // days, each with the test to run before that. A forecast is no alert, so
    // it has a panel of its own, and a slow or failed one leaves the list of
    // alerts alone. The names come from another tool and stay text.
    import { CONNECT_GUIDE_URL } from '#lib/alerts.js';
    import { api } from '#lib/api.js';
    import { testHref } from '#lib/drafts.js';
    import { HOW_SURE, pastText, quietText, SURE_GUIDE_URL, WHICH_FILTERS } from '#lib/expected.js';
    import { errorText } from '#lib/manual.js';
    import { aheadNumbers, aheadTitle } from '#lib/odd.js';
    import type { ExpectedLimits } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import Panel from './Panel.svelte';
    import SourceBadge from './SourceBadge.svelte';
    import State from './State.svelte';

    let {
        service,
        environment,
    }: {
        /** Only this service; every one when empty. */
        service: string;
        /** Only this environment; every one when empty. */
        environment: string;
    } = $props();

    const SPACED = 'margin-bottom: var(--space-4)';

    let answer = $state<ExpectedLimits | null>(null);
    let error = $state<string | null>(null);

    $effect(() => {
        let cancelled = false;
        answer = null;
        error = null;
        api.expectedLimits({ service, environment })
            .then((found) => !cancelled && (answer = found))
            .catch((e) => !cancelled && (error = errorText(e)));
        return () => {
            cancelled = true;
        };
    });

    const past = $derived(answer ? pastText(answer) : null);
    const quiet = $derived(answer ? quietText(answer, Boolean(service || environment)) : null);
</script>

{#snippet pastLine()}
    {#if past}<span data-testid="expected-past">
            {past} <a href="/metrics">See Metrics</a>.
        </span>{/if}
{/snippet}

{#if error}
    <State kind="error" panel style={SPACED} data-testid="expected-failed">
        Tumult could not look at the next 7 days: {error}. The list of alerts does not need it. Load
        the page again to try once more.
    </State>
{:else if !answer}
    <State kind="loading" style={SPACED} data-testid="expected-loading">
        Looking at the next 7 days…
    </State>
{:else if answer.expected.length === 0 && quiet}
    <p class="dim quiet" data-testid="expected-quiet">
        {quiet.text}
        <a href={quiet.link.href}>{quiet.link.label}</a>.
        {@render pastLine()}
    </p>
{:else}
    <Panel
        title="Expected in the next 7 days"
        tag="section"
        style={SPACED}
        data-testid="expected-limits"
    >
        <p class="dim">
            These are forecasts, not alerts that came. One goes away by itself when the numbers no
            longer say it.
            {@render pastLine()}
        </p>
        <ul>
            {#each answer.expected as row (`${row.environment} ${row.source} ${row.service}`)}
                <li data-testid="expected-limit">
                    <p>
                        <Badge tone="warn" label="Expected" />
                        {#if row.made_up}<Badge tone="neutral" label="made up" />{/if}
                        <strong>{aheadTitle(row)}</strong>
                        <span class="dim">{row.environment}, from {row.source}</span>
                    </p>
                    <p>
                        <SourceBadge model={row.model} />
                        Slowest hour of a day in the next 7 days: {aheadNumbers(row)}. The limit is
                        the SLO
                        <a href={`/slos/${encodeURIComponent(row.limit?.slo ?? '')}`}>
                            {row.limit?.slo}
                        </a>.
                    </p>
                    {#if row.test.can_make}
                        <p data-testid="expected-test">
                            Test to run before that: <b>{row.test.summary.does}</b>.
                            {row.test.summary.passes}
                            <a href={testHref(row.test.candidate)}>See the test</a>
                        </p>
                    {:else}
                        <p data-testid="expected-test">
                            {row.test.run_again ? '' : 'No test to suggest. '}{row.test.why_not}
                            {row.test.what_to_do}
                            {#if row.test.run_again}
                                <a href={`/experiments?target=${encodeURIComponent(row.service)}`}>
                                    See its experiments
                                </a>
                            {:else if row.made_up}
                                <a href={CONNECT_GUIDE_URL}>Connect Tumult to your tools</a>
                            {/if}
                        </p>
                    {/if}
                </li>
            {/each}
        </ul>
        <p class="dim" data-testid="expected-sure">
            {HOW_SURE} <a href={SURE_GUIDE_URL}>How sure this is</a>
        </p>
        <p class="dim">{WHICH_FILTERS}</p>
    </Panel>
{/if}

<style>
    ul {
        list-style: none;
        margin: 0;
        padding: 0;
        font-size: var(--font-size-sm);
    }
    li {
        padding: var(--space-3) 0;
        border-bottom: var(--border-width-sm) solid var(--border);
        overflow-wrap: anywhere;
    }
    p {
        margin: var(--space-1) 0 0;
    }
    .quiet {
        margin: 0 0 var(--space-4);
    }
    .dim {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
</style>
