<script lang="ts">
    // SLOs: each SLO the lake keeps, with how it stands over its window, the
    // days up to the last complete UTC day. An active SLO counts for DORA; a
    // draft waits for an approver. The numbers come from the days the lake
    // counted from the telemetry of the service. The test advice says how
    // hard to test each SLO now, by its error budget.
    import { onMount } from 'svelte';
    import { api } from '#lib/api.js';
    import { bandText, budgetText, burnText, percent } from '#lib/slos.js';
    import type { SloSummary } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    let slos = $state<SloSummary[] | null>(null);
    let error = $state<string | null>(null);

    onMount(() => {
        api.slos()
            .then((answer) => (slos = answer.slos))
            .catch((e) => (error = e instanceof Error ? e.message : String(e)));
    });

    const verdict = (met: boolean | null) =>
        met === null ? 'not checked' : met ? 'met' : 'missed';
</script>

<PageHeader title="SLOs" sub="How each service meets its objective over its window">
    <a class="btn primary new" href="/slos/new">New SLO</a>
</PageHeader>

{#if error}
    <State kind="error">Failed to load the SLOs: {error}</State>
{:else if !slos}
    <State kind="loading" height={240} />
{:else if slos.length === 0}
    <State kind="empty" panel action={{ href: '/slos/new', label: 'Define the first SLO' }}>
        No SLO yet. An SLO sets a target for a service over a window of days.
    </State>
{:else}
    <Panel title="Objectives" scroll>
        <table class="data">
            <caption class="sr-only">
                Each SLO with its attainment, error budget left, burn rate and test advice over its
                window
            </caption>
            <thead>
                <tr>
                    <th scope="col">SLO</th>
                    <th scope="col">Attainment</th>
                    <th scope="col">Budget left</th>
                    <th scope="col">Burn, last day</th>
                    <th scope="col">Test advice</th>
                    <th scope="col">Target</th>
                    <th scope="col">Status</th>
                    <th scope="col">Service</th>
                </tr>
            </thead>
            <tbody>
                {#each slos as slo (slo.id)}
                    {const evaluation = $derived(slo.evaluation)}
                    <tr data-slo={slo.id}>
                        <th scope="row">
                            <a class="row-link" href="/slos/{encodeURIComponent(slo.id)}">
                                {slo.name}
                            </a>
                            <span class="line mono dim">{slo.id}</span>
                        </th>
                        <td class="mono">
                            {percent(evaluation.attainment)}
                            <Badge kind="verdict" value={verdict(evaluation.met)} />
                        </td>
                        <td class="mono">{budgetText(evaluation.budget_left)}</td>
                        <td class="mono">{burnText(evaluation.burn_rate_last_day)}</td>
                        <td class="advice">
                            <Badge
                                kind="advice"
                                value={slo.test_advice.band}
                                label={bandText(slo.test_advice.band)}
                                title={slo.test_advice.reason}
                                data-testid="slo-advice"
                            />
                            <span class="sr-only">{slo.test_advice.reason}</span>
                        </td>
                        <td class="mono">
                            {percent(slo.target)}
                            <span class="line dim">{slo.window_days} days</span>
                        </td>
                        <td><Badge kind="slo" value={slo.status} /></td>
                        <td>
                            {slo.service}
                            {#if slo.environment}<span class="dim">· {slo.environment}</span>{/if}
                            <span class="line dim">{slo.kind}</span>
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
    </Panel>
{/if}

<style>
    .new {
        margin-left: auto;
    }
    .line {
        display: block;
    }
    /* The reason for a screen reader stays in its cell, so a phone does
       not scroll sideways to reach it. */
    .advice {
        position: relative;
    }
    table.data th[scope='row'] {
        white-space: nowrap;
    }
    /* On a phone the name and the id wrap, so the numbers beside them show
       without a scroll of the table. */
    @media (max-width: 800px) {
        table.data th[scope='row'] {
            white-space: normal;
        }
    }
</style>
