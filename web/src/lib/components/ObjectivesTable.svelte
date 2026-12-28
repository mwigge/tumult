<script lang="ts">
    // The objectives of the latest run of each experiment: the verdict in a
    // word and a sign, and the margin as a number.
    import { fmtMargin, fmtValue } from '#lib/evidence.js';
    import { objectiveRows, observedText, VERDICT_STATES } from '#lib/objectives.js';
    import type { NfrCell } from '#lib/types.js';
    import MoreRows, { FIRST_ROWS, isLong } from './MoreRows.svelte';
    import StateLegend from './StateLegend.svelte';
    import StateMark from './StateMark.svelte';

    let { cells }: { cells: NfrCell[] } = $props();

    let open = $state(false);
    const rows = $derived(objectiveRows(cells));
    const shown = $derived(open || !isLong(rows.length) ? rows : rows.slice(0, FIRST_ROWS));

    const LEGEND = [
        { look: VERDICT_STATES.breached, means: 'the last run went past the limit.' },
        { look: VERDICT_STATES['no verdict'], means: 'the last run could not decide it.' },
        { look: VERDICT_STATES.met, means: 'the last run stayed within the limit.' },
    ];
</script>

<p class="table-lead">
    Did the last run of each experiment keep its limits? The margin is the room that was left. A
    minus says how far past the limit it was. What is breached comes first.
</p>
<div class="table-frame ruled">
    <table class="data" aria-label="Objectives by target">
        <thead>
            <tr>
                <th scope="col">Target</th>
                <th scope="col">Objective</th>
                <th scope="col">Verdict</th>
                <th scope="col" class="num">Margin</th>
                <th scope="col" class="num">Observed</th>
                <th scope="col" class="num">Limit</th>
            </tr>
        </thead>
        <tbody>
            {#each shown as row, i (i)}
                <tr>
                    <th scope="row" class="mono">{row.label}</th>
                    <td>
                        <span class="mono">{row.nfr_id}</span>
                        <span class="experiment">{row.experiment}</span>
                    </td>
                    <td><StateMark look={VERDICT_STATES[row.verdict]} /></td>
                    <td class="mono num">{fmtMargin(row.margin)}</td>
                    <td class="mono num">{observedText(row)}</td>
                    <td class="mono num">{fmtValue(row.threshold)}</td>
                </tr>
            {/each}
        </tbody>
    </table>
</div>
<MoreRows total={rows.length} what="objectives" bind:open />
<StateLegend items={LEGEND} />

<style>
    .experiment {
        display: block;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        overflow-wrap: anywhere;
    }
</style>
