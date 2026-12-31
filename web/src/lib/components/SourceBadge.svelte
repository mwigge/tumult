<script lang="ts">
    // Says of a number that it was measured, or which model predicted it: the
    // words, with the line that the chart draws it in. `model` is null for a
    // measured one.
    import { sourceWords } from '#lib/sources.js';

    let { model }: { model: string | null } = $props();
</script>

<span class="source" data-testid="source">
    <i class={{ predicted: model !== null }} aria-hidden="true"></i>{sourceWords(model)}
</span>

<style>
    .source {
        display: inline-block;
        padding: 0 var(--space-2);
        border: var(--border-width-sm) solid var(--border-strong);
        border-radius: var(--radius-pill);
        color: var(--text);
        font-size: var(--font-size-xs);
        font-weight: var(--font-weight-strong);
        white-space: nowrap;
    }
    i {
        display: inline-block;
        width: 14px;
        margin-right: var(--space-1);
        border-top: var(--border-width-md) solid var(--text);
        vertical-align: middle;
    }
    i.predicted {
        border-top: var(--border-width-md) dashed var(--accent);
    }
</style>
