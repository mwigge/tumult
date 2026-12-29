<script lang="ts">
    import type { Kpi } from '#lib/types.js';
    import { fmtDelta, fmtKpi } from '#lib/api.js';
    import { changeLook } from '#lib/kpi.js';
    import Sparkline from './Sparkline.svelte';

    let { kpi }: { kpi: Kpi } = $props();
    const delta = $derived(fmtDelta(kpi.delta, kpi.unit));
    const look = $derived(changeLook(kpi.name, delta.cls));
</script>

<div class="kpi panel">
    <div class="label">{kpi.label}</div>
    <div class="row">
        <div>
            <span class="value mono">{fmtKpi(kpi.value, kpi.unit)}</span>
            {#if delta.text}
                <span class="delta" title="compared with the time before, of the same length">
                    {#if look.sign}
                        <span aria-hidden="true" style:color={look.color}>{look.sign}</span>
                    {/if}
                    {delta.text}
                    {look.word}
                </span>
            {/if}
        </div>
        <Sparkline points={kpi.spark} color="var(--accent)" />
    </div>
</div>

<style>
    .kpi {
        min-width: 0;
    }
    .label {
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-md);
        margin-bottom: var(--space-2);
    }
    .row {
        display: flex;
        justify-content: space-between;
        align-items: flex-end;
        gap: var(--space-2);
    }
    .value {
        font-size: var(--font-size-3xl);
        font-weight: var(--font-weight-strong);
    }
    .delta {
        font-size: var(--font-size-xs);
        margin-left: var(--space-2);
        color: var(--text-dim);
        white-space: nowrap;
    }
</style>
