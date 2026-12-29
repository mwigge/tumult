<script lang="ts">
    // A state in the cell of a table: its sign in a small box, then its word.
    // A screen reader reads the word alone.
    import { INK_ON_FILL } from '#lib/chart-theme.js';
    import type { StateLook } from '#lib/state-look.js';

    let { look }: { look: StateLook } = $props();
</script>

<span class="state-mark" style:--state={look.color} style:--ink={INK_ON_FILL}>
    <span class={['sign', { filled: look.filled }]} aria-hidden="true">{look.sign}</span>
    {look.word}
</span>

<style>
    .state-mark {
        display: inline-flex;
        align-items: baseline;
        gap: var(--space-1);
        color: var(--text);
        white-space: nowrap;
    }
    .sign {
        display: inline-grid;
        place-items: center;
        flex: none;
        width: 16px;
        height: 16px;
        border: var(--border-width-sm) solid var(--state);
        border-radius: var(--radius-xs);
        color: var(--state);
        font-size: var(--font-size-3xs);
        font-weight: var(--font-weight-bold);
        line-height: var(--line-height-tight);
    }
    .sign.filled {
        background: var(--state);
        color: var(--ink);
    }
</style>
