<script lang="ts">
    // The evidence behind one requirement row, as a drawer: every function
    // of the row with its status and the records that scored it. An SLO a
    // feed row reads links its page. A run of a testing row that named an
    // SLO shows it with its band at start and the budget it burned. It is
    // a wide modal Drawer, with no shade, that its requirement names.
    import { api } from '#lib/api.js';
    import { pct } from '#lib/dora.js';
    import { burnedText } from '#lib/slo-budget.js';
    import type { DoraArticleReport, DoraExpectation, DoraRequirement } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import Drawer from './Drawer.svelte';
    import State from './State.svelte';

    let { row, lei, onclose }: { row: DoraExpectation; lei: string; onclose: () => void } =
        $props();

    const title = $props.id();
    let doc = $state<DoraArticleReport | null>(null);
    let error = $state<string | null>(null);

    $effect(() => {
        const wanted = row;
        let cancelled = false;
        doc = null;
        error = null;
        api.doraArticle(wanted.article, lei)
            .then((d) => !cancelled && (doc = d))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    const requirement = $derived<DoraRequirement | null>(
        doc?.requirements.find((r) => r.id === row.id) ?? null,
    );

    const day = (ns: number) => new Date(ns / 1e6).toISOString().slice(0, 10);
    const sloPage = (id: string) => `/slos/${encodeURIComponent(id)}`;
</script>

<Drawer labelledby={title} {onclose} width="wide" data-testid="evidence-drawer">
    <div class="top">
        <div>
            <div class="mono">{row.cite}</div>
            <div class="title" id={title}>{row.title}</div>
            <div class="dim mono">{row.id}</div>
            {#if row.help}<div class="dim" data-testid="row-help">{row.help}</div>{/if}
        </div>
        <button onclick={onclose}>Close</button>
    </div>
    {#if error}
        <State kind="error">Failed to load the evidence: {error}</State>
    {:else if !doc}
        <State kind="loading" height={120} />
    {:else if !requirement}
        <State kind="empty">This row is not part of Art. {row.article} for this profile.</State>
    {:else}
        <div class="dim">
            expected {requirement.expected} · actual {requirement.status_text} ·
            {requirement.window_days === null
                ? 'no window'
                : `window ${requirement.window_days} days`}
            {#if requirement.scope_basis === 'house'}· scope set by the house{/if}
        </div>
        {#each requirement.entities as cell (cell.entity_id)}
            <section>
                <h3 class="function">
                    <span class="mono">{cell.entity_id}</span>
                    <span class="dim">{cell.tier}</span>
                    <Badge tone="neutral" label={cell.status_text} />
                </h3>
                <div class="dim">
                    {cell.streak_days} stored day{cell.streak_days === 1 ? '' : 's'} in a row
                    {#if cell.days_until_operating !== null}
                        · {cell.days_until_operating} to go until operating
                    {/if}
                </div>
                {#if cell.reason}<div class="dim">{cell.reason}</div>{/if}
                {#if cell.evidence && cell.evidence.length > 0}
                    <table class="data">
                        <thead>
                            <tr>
                                <th>Record</th><th>Source</th><th>Date</th><th>Outcome</th>
                                <th>Counts for</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each cell.evidence as e (e.evidence_id)}
                                <tr>
                                    <td>
                                        {#if e.source === 'slo'}
                                            <a class="mono" href={sloPage(e.evidence_id)}>
                                                {e.evidence_id}
                                            </a>
                                        {:else}
                                            <span class="mono">{e.evidence_id}</span>
                                        {/if}
                                        {#if e.experiment}<div class="dim">{e.experiment}</div>{/if}
                                        {#if e.approval}<div class="dim">{e.approval}</div>{/if}
                                        {#each e.slos ?? [] as cost (cost.slo_id)}
                                            <div class="dim" data-testid="slo-cost">
                                                SLO <a href={sloPage(cost.slo_id)}>{cost.name}</a>
                                                · band at start {cost.band_at_start ?? 'not kept'}
                                                · budget burned {burnedText(cost.budget_burned)}
                                            </div>
                                        {/each}
                                    </td>
                                    <td>
                                        {e.source}{e.kind ? ` · ${e.kind}` : ''}{e.exercise_type
                                            ? ` · ${e.exercise_type}`
                                            : ''}
                                    </td>
                                    <td class="mono">{day(e.at_ns)} ({e.age_days} d)</td>
                                    <td>{e.outcome}</td>
                                    <td class="mono">{pct(e.v)}</td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                {:else}
                    <State kind="empty">No record on file for this function.</State>
                {/if}
            </section>
        {/each}
        {#if doc.disclaimer}<div class="dim foot">{doc.disclaimer}</div>{/if}
    {/if}
</Drawer>

<style>
    .top {
        display: flex;
        justify-content: space-between;
        align-items: flex-start;
        gap: var(--space-3);
        margin-bottom: var(--space-2);
    }
    .top button {
        background: var(--bg-hover);
        color: var(--text);
        border: var(--border-width-sm) solid var(--border-strong);
        border-radius: var(--radius-md);
        padding: var(--space-1) var(--space-3);
        font: inherit;
        font-size: var(--font-size-xs);
        cursor: pointer;
    }
    .title {
        font-weight: var(--font-weight-strong);
    }
    section {
        margin-top: var(--space-4);
    }
    /* The line of one function, not the small capital label that a
       drawer gives the heading of a section: this selector outranks it. */
    section h3.function {
        margin: 0 0 var(--space-1);
        font-size: var(--font-size-md);
        text-transform: none;
        letter-spacing: normal;
        color: inherit;
        display: flex;
        gap: var(--space-2);
        align-items: baseline;
    }
    .foot {
        margin-top: var(--space-4);
    }
</style>
