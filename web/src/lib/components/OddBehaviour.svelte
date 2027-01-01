<script lang="ts">
    // Services that behave in an odd way or are on their way to a limit, by
    // the hourly numbers of the connected tools. Each says in plain words
    // what is odd, then the numbers. A run of Tumult in the same time is
    // shown beside it: a time, and no proof of a cause. The names come from
    // another tool and stay text.
    import { api, fmtTs } from '#lib/api.js';
    import {
        ODD_GUIDE_URL,
        aheadNumbers,
        aheadTitle,
        comparedText,
        hasMadeUp,
        missingText,
        oddNumbers,
        oddTitle,
        seriesName,
        urgent,
    } from '#lib/odd.js';
    import type { OddBehaviour } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import Panel from './Panel.svelte';
    import SourceBadge from './SourceBadge.svelte';
    import State from './State.svelte';

    const SPACED = 'margin-bottom: var(--space-4)';

    let answer = $state<OddBehaviour | null>(null);
    let error = $state<string | null>(null);

    $effect(() => {
        api.oddBehaviour()
            .then((found) => (answer = found))
            .catch((e) => (error = e instanceof Error ? e.message : String(e)));
    });

    const compared = $derived(answer ? comparedText(answer) : null);
    const limits = $derived(answer ? urgent(answer.ahead) : []);
    /** With no connected tool there is nothing to compare, and no panel. */
    const hasSeries = $derived(compared !== null || (answer?.too_little.length ?? 0) > 0);
    const more = $derived(answer ? answer.odd_total - answer.odd.length : 0);
    const where = (row: { environment: string; source: string }) =>
        `${row.environment}, from ${row.source}`;
</script>

{#if error}
    <State kind="error" panel style={SPACED}>Failed to look for odd behaviour: {error}</State>
{:else if answer && hasSeries}
    <Panel title="Odd behaviour and limits" tag="section" style={SPACED} data-testid="odd">
        {#if hasMadeUp(answer)}
            <p class="note" data-testid="odd-made-up">
                <Badge tone="neutral" label="made up" />
                The numbers of the services that begin with <b>made-up</b> are made up for this demo.
                No tool sent them. They show what you see after three weeks with a connected tool.
            </p>
        {/if}
        <ul>
            {#each limits as ahead (`${ahead.environment} ${ahead.source} ${ahead.service}`)}
                <li data-testid="odd-limit">
                    <strong>{aheadTitle(ahead)}</strong>
                    <span class="dim">{where(ahead)}</span>
                    <p>
                        <SourceBadge model={ahead.model} />
                        Slowest hour of a day in the next 7 days: {aheadNumbers(ahead)}. The limit
                        is the SLO
                        <a href={`/slos/${encodeURIComponent(ahead.limit?.slo ?? '')}`}>
                            {ahead.limit?.slo}
                        </a>.
                    </p>
                </li>
            {/each}
            {#each answer.odd as odd (`${odd.environment} ${odd.source} ${odd.service} ${odd.series} ${odd.from_ns}`)}
                <li data-testid="odd-time">
                    <strong>{oddTitle(odd)}</strong>
                    <span class="dim">
                        {fmtTs(odd.from_ns)} to {fmtTs(odd.to_ns)}, {where(odd)}
                    </span>
                    <p>
                        {#if !odd.made_up}<SourceBadge model={null} />{/if}
                        {oddNumbers(odd)}
                    </p>
                    {#if odd.runs.length > 0}
                        <p class="dim" data-testid="odd-runs">
                            Tumult ran in the same time, which does not say that it was the cause:
                            {#each odd.runs as run, i (run.id)}{i > 0 ? ', ' : ''}<a
                                    href={`/runs/${encodeURIComponent(run.id)}`}
                                >
                                    {run.name ?? run.id}
                                </a>{run.target ? ` on ${run.target}` : ''}{/each}{odd.more_runs > 0
                                ? ` and ${odd.more_runs} more`
                                : ''}.
                        </p>
                    {/if}
                </li>
            {/each}
        </ul>
        {#if more > 0}<p class="dim">{more} older ones are not shown.</p>{/if}
        <p class="dim" data-testid="odd-compared">
            {compared} <a href={ODD_GUIDE_URL}>How Tumult compares</a>
        </p>
        {#if answer.too_little.length > 0}
            <details data-testid="odd-missing">
                <summary>
                    {answer.too_little.length} series {answer.too_little.length === 1
                        ? 'has'
                        : 'have'} too little history: 3 weeks are needed
                </summary>
                <ul class="plain">
                    {#each answer.too_little as row (`${row.environment} ${row.source} ${row.service} ${row.series}`)}
                        <li>{missingText(row)}</li>
                    {/each}
                </ul>
            </details>
        {/if}
        {#if answer.ahead.length > 0}
            <details data-testid="odd-ahead">
                <summary>The next 7 days of {answer.ahead.length} series</summary>
                <div data-scroll>
                    <table class="data" aria-label="The next 7 days">
                        <thead>
                            <tr>
                                <th>Service</th><th>Environment</th><th>What</th>
                                <th>Highest day</th><th>Limit</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each answer.ahead as row (`${row.environment} ${row.source} ${row.service} ${row.series}`)}
                                <tr>
                                    <td>{row.service}</td>
                                    <td>{row.environment}</td>
                                    <td>{seriesName(row.series)}</td>
                                    <td>
                                        {aheadNumbers(row)}
                                        <SourceBadge model={row.model} />
                                    </td>
                                    <td>{row.limit ? aheadTitle(row) : 'no SLO sets one'}</td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>
            </details>
        {/if}
    </Panel>
{/if}

<style>
    ul {
        margin: 0;
        padding: 0;
        list-style: none;
        display: grid;
        gap: var(--space-3);
        font-size: var(--font-size-sm);
    }
    p {
        margin: var(--space-1) 0 0;
        font-size: var(--font-size-sm);
    }
    .note {
        margin: 0 0 var(--space-3);
    }
    details {
        margin-top: var(--space-3);
        font-size: var(--font-size-xs);
    }
    .plain {
        margin-top: var(--space-2);
        gap: var(--space-1);
        font-size: var(--font-size-xs);
    }
</style>
