<script lang="ts">
    // The colour legend of a chart: one line under it, with a small swatch
    // of each colour the chart draws next to the word for it. The chart is
    // a canvas; this line is text, so it reads without a pointer. `id` is
    // the id of the chart it explains.
    import { INK_ON_FILL } from '#lib/chart-theme.js';
    import type { LegendItem } from '#lib/legend.js';

    let { items, id }: { items: LegendItem[]; id?: string } = $props();
</script>

<div class="legend" data-legend={id}>
    {#each items as item (item.label)}
        <span class="item">
            {#if item.glyph}
                <b style:color={item.color}>{item.glyph}</b>
            {:else if item.mark === 'hatch'}
                <i class="swatch hatch"></i>
            {:else if item.color}
                <i
                    class="swatch {item.mark ?? 'box'}"
                    style:--swatch={item.color}
                    style:--ink={INK_ON_FILL}
                ></i>
            {/if}
            {item.label}
        </span>
    {/each}
</div>

<style>
    .legend {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2) var(--space-4);
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin: var(--space-2) 0 var(--space-3);
    }
    .swatch {
        display: inline-block;
        width: 14px;
        height: 10px;
        vertical-align: middle;
        margin-right: var(--space-1);
    }
    .swatch.box,
    .swatch.stripes {
        background: var(--swatch);
        border: var(--border-width-sm) solid var(--border-strong);
        border-radius: var(--radius-xs);
    }
    .swatch.stripes {
        background: repeating-linear-gradient(135deg, var(--swatch) 0 3px, var(--ink) 3px 4px);
    }
    .swatch.line,
    .swatch.dashed,
    .swatch.dotted {
        height: 0;
        border-top: var(--border-width-md) solid var(--swatch);
    }
    .swatch.dashed {
        border-top-style: dashed;
    }
    .swatch.dotted {
        border-top-style: dotted;
    }
    .swatch.hatch {
        border: var(--border-width-sm) solid var(--border-strong);
        background: repeating-linear-gradient(135deg, var(--text-dim) 0 1px, transparent 1px 4px);
    }
</style>
