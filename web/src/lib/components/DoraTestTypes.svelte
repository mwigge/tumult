<script lang="ts">
    // The twelve test types of DORA Art. 25(1) for the legal entity: what
    // Tumult evidence each has in the window, from runs, records or none.
    // A view, not a score: the Art. 25(1) row keeps its own rule.
    import type { DoraTestTypeCount, DoraTestTypes } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import Panel from './Panel.svelte';

    let { types }: { types: DoraTestTypes } = $props();

    const countOf = (id: string): DoraTestTypeCount =>
        types.entity.find((c) => c.id === id) ?? {
            id,
            runs: 0,
            records: 0,
            count: 0,
            source: 'none',
        };
    const held = $derived(types.catalogue.filter((t) => countOf(t.id).count > 0).length);
</script>

<Panel tag="section" title="Test types of Art. 25(1)" data-testid="dora-test-types" scroll>
    <p>
        {held} of {types.catalogue.length} types hold evidence in the last {types.window_days} days. The
        types are those of
        <a href={types.source_url} rel="external noopener noreferrer" target="_blank"
            >DORA {types.cite}</a
        >.
    </p>
    <table class="data">
        <caption>{types.cite} test types</caption>
        <thead>
            <tr>
                <th scope="col">Test type</th>
                <th scope="col" class="num">In {types.window_days} days</th>
                <th scope="col">Source</th>
            </tr>
        </thead>
        <tbody>
            {#each types.catalogue as t (t.id)}
                {@const c = countOf(t.id)}
                <tr data-test-type={t.id}>
                    <th scope="row">
                        {t.title}
                        <div class="dim">{t.evidenced_by}</div>
                    </th>
                    <td class="mono num">{c.count}</td>
                    <td>
                        <Badge tone={c.count > 0 ? 'ok' : 'neutral'} label={c.source} />
                    </td>
                </tr>
            {/each}
        </tbody>
    </table>
    <div class="foot">{types.note}</div>
</Panel>

<style>
    caption {
        text-align: left;
        font-weight: var(--font-weight-strong);
        padding-bottom: var(--space-2, 8px);
    }
    th[scope='row'] {
        font-weight: normal;
    }
</style>
