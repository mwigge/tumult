<script lang="ts">
    // From where each tested service was looked at: a row for each service
    // and a column for each place. Each cell says its state in a word and a
    // sign, so the table reads without its colours. Below it, what to do
    // about each kind of gap.
    import { coverageLabels } from '#lib/coverage.js';
    import { layerWord, PLACE_STATES } from '#lib/layer.js';
    import { gapsTogether } from '#lib/layer-table.js';
    import type { LayerCoverage } from '#lib/types.js';
    import LayerGaps from './LayerGaps.svelte';
    import LayerLegend from './LayerLegend.svelte';
    import LayerState from './LayerState.svelte';
    import MoreRows, { FIRST_ROWS, isLong } from './MoreRows.svelte';
    import State from './State.svelte';
    import StateLegend from './StateLegend.svelte';

    let { coverage }: { coverage: LayerCoverage } = $props();

    let open = $state(false);
    const labels = $derived(coverageLabels(coverage.targets));
    const rows = $derived(coverage.targets.map((row, i) => ({ ...row, label: labels[i] })));
    const shown = $derived(open || !isLong(rows.length) ? rows : rows.slice(0, FIRST_ROWS));

    const LEGEND = $derived([
        {
            look: PLACE_STATES.checked,
            means: `a check of a test read it in the last ${coverage.days} days.`,
        },
        {
            look: PLACE_STATES.recorded,
            means: 'the service sends metrics, logs or traces, and no check read them.',
        },
        { look: PLACE_STATES.gap, means: 'something to do, see below the table.' },
        {
            look: PLACE_STATES.stale,
            means: `the last check is older than ${coverage.days} days. Run the test again.`,
        },
        { look: PLACE_STATES.none, means: 'nothing is there, and that is often fine.' },
        {
            look: PLACE_STATES.not_said,
            means: 'a check does not say where it looks from. It is no gap.',
        },
        {
            look: PLACE_STATES.not_recorded,
            means: 'the last run of a test is older than 3.2.0, or the lake has no journal of it. Run the test again. It is no gap.',
        },
    ]);
</script>

<div data-testid="by-layer">
    <p class="table-lead">
        Did a test use the service as a user does, or only ask how it feels? The service with most
        gaps comes first.
    </p>
    {#if rows.length === 0}
        <State kind="empty">
            No run of an experiment names its target yet. A manual exercise has no check, so it does
            not show here.
        </State>
    {:else}
        <div class="table-frame ruled">
            <table class="data" aria-label="Coverage by layer">
                <thead>
                    <tr>
                        <th scope="col">Target</th>
                        {#each ['black', 'grey', 'white'] as const as layer (layer)}
                            <th scope="col">{layerWord(layer)}</th>
                        {/each}
                    </tr>
                </thead>
                <tbody>
                    {#each shown as row, i (i)}
                        <tr>
                            <th scope="row" class="mono">{row.label}</th>
                            {#each row.places as place (place.layer)}
                                <td><LayerState {place} /></td>
                            {/each}
                        </tr>
                    {/each}
                </tbody>
            </table>
        </div>
        <MoreRows total={rows.length} what="services" bind:open />
        <LayerGaps gaps={gapsTogether(coverage)} />
        <LayerLegend />
        <StateLegend items={LEGEND} />
    {/if}
</div>

<style>
    /* A phone shows every place at once: a long state takes two lines. */
    @media (max-width: 800px) {
        .table-frame.ruled table.data tr > :not(:first-child) {
            padding-inline: var(--space-1);
        }
        td :global(.state-mark) {
            white-space: normal;
        }
    }
</style>
