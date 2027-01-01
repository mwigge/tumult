<script lang="ts">
    // Where the test of a run looked from: outside, told by the service, or
    // inside it. Then what to do about what is missing, and what the run
    // acted on. What a check read and what the lake only recorded are two
    // states, for only a check can fail a test.
    import { LAYER_GUIDE_URL } from '#lib/layer.js';
    import { actsOn, LOOK_STATES, lookRows, notSaid } from '#lib/run-looks.js';
    import type { ExperimentDetail } from '#lib/types.js';
    import Panel from './Panel.svelte';
    import StateLegend from './StateLegend.svelte';
    import StateMark from './StateMark.svelte';

    let { detail }: { detail: ExperimentDetail } = $props();

    const journal = $derived(detail.evidence !== null);
</script>

{#if detail.looks}
    {const looks = $derived(detail.looks)}
    {const silent = $derived(notSaid(looks))}
    {const faults = $derived(actsOn(looks.acts_on))}
    <Panel
        title="What this test looked at"
        style="margin-bottom: var(--space-4)"
        data-testid="run-looks"
    >
        <div class="table-frame ruled">
            <table class="data" aria-label="Where the test looked from">
                <thead>
                    <tr>
                        <th scope="col">Looked from</th>
                        <th scope="col">State</th>
                        <th scope="col">What</th>
                    </tr>
                </thead>
                <tbody>
                    {#each lookRows(looks, journal) as row (row.place)}
                        <tr>
                            <th scope="row">{row.place}</th>
                            <td><StateMark look={row.look} /></td>
                            <td class="what">{row.what}</td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
        {#if silent.length > 0}
            <p data-testid="looks-not-said">
                Tumult can not know what {silent.map((name) => `"${name}"`).join(', ')} looks at. Add
                a line to the step: <code>layer: black</code>, <code>grey</code>,
                <code>white</code> or <code>none</code>.
                <a href={LAYER_GUIDE_URL}>How to say it</a>
            </p>
        {/if}
        {#if journal}
            <p data-testid="looks-acts-on">
                <b>Acts on:</b>
                {faults || 'nothing, no step of this run changed the system'}
            </p>
        {/if}
        <p class="legend">
            <b>Outside</b> (black box): it used the service as a user does. <b>Told</b> (grey box):
            what the service says about itself. <b>Inside</b> (white box): the work inside its code, through
            its traces.
        </p>
        <StateLegend items={LOOK_STATES} />
    </Panel>
{/if}

<style>
    p {
        margin: var(--space-3) 0 0;
    }
    .what {
        overflow-wrap: anywhere;
    }
    .legend {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
</style>
