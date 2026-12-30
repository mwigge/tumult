<script lang="ts">
    // Which kind of test ran on which target, and when: a row for each target
    // and a column for each discipline. Each cell says its state in a word
    // and a sign, so the table reads without its colours.
    import { fmtAgo, fmtTs } from '#lib/api.js';
    import {
        COVERAGE_STATES,
        coverageRows,
        disciplineLabel,
        STALE_AFTER_DAYS,
    } from '#lib/coverage.js';
    import type { Coverage } from '#lib/types.js';
    import MoreRows, { FIRST_ROWS, isLong } from './MoreRows.svelte';
    import StateLegend from './StateLegend.svelte';
    import StateMark from './StateMark.svelte';

    let { coverage }: { coverage: Coverage } = $props();

    let open = $state(false);
    const rows = $derived(coverageRows(coverage.targets));
    const shown = $derived(open || !isLong(rows.length) ? rows : rows.slice(0, FIRST_ROWS));

    const LEGEND = [
        {
            look: COVERAGE_STATES.covered,
            means: `a test ran in the last ${STALE_AFTER_DAYS} days. It may have passed or failed.`,
        },
        {
            look: COVERAGE_STATES.stale,
            means: `the last run is older than ${STALE_AFTER_DAYS} days. Run the test again.`,
        },
        { look: COVERAGE_STATES.missing, means: 'no test of this kind ever ran on the target.' },
    ];
</script>

<p class="table-lead">
    Which kind of test ran on which target, and when. The target with most gaps comes first.
</p>
<div class="table-frame ruled">
    <table class="data" aria-label="Test coverage by target and kind of test">
        <thead>
            <tr>
                <th scope="col">Target</th>
                {#each coverage.kinds as kind (kind)}
                    <th scope="col">{disciplineLabel(kind)}</th>
                {/each}
            </tr>
            <tr data-testid="coverage-share">
                <th scope="row">Targets covered</th>
                {#each coverage.kinds as kind (kind)}
                    {const share = $derived(coverage.portfolio.find((k) => k.kind === kind))}
                    <td>{share?.covered ?? 0} of {rows.length}</td>
                {/each}
            </tr>
        </thead>
        <tbody>
            {#each shown as row, i (i)}
                <tr>
                    <th scope="row" class="mono">{row.label}</th>
                    {#each coverage.kinds as kind (kind)}
                        {const cell = $derived(row.cells.find((c) => c.kind === kind))}
                        <td>
                            <StateMark look={COVERAGE_STATES[cell?.status ?? 'missing']} />
                            {#if cell?.last_run_ns}
                                <span class="when" title="last run {fmtTs(cell.last_run_ns)}">
                                    {fmtAgo(cell.last_run_ns)}, {cell.runs}
                                    {cell.runs === 1 ? 'run' : 'runs'}
                                </span>
                            {/if}
                        </td>
                    {/each}
                </tr>
            {/each}
        </tbody>
    </table>
</div>
<MoreRows total={rows.length} what="targets" bind:open />
<StateLegend items={LEGEND} />

<style>
    .when {
        display: block;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        white-space: nowrap;
    }
</style>
