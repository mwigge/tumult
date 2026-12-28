<script lang="ts" module>
    /** How many rows a table of the Resilience page shows before a person asks for all. */
    export const FIRST_ROWS = 15;
</script>

<script lang="ts">
    // The button under a long table that shows every row, and the first ones
    // again. A table with no more than the first rows has no button.
    let {
        total,
        what,
        open = $bindable(false),
    }: { total: number; what: string; open?: boolean } = $props();
</script>

{#if total > FIRST_ROWS}
    <button class="btn" aria-expanded={open} onclick={() => (open = !open)}>
        {open ? `Show the first ${FIRST_ROWS} ${what}` : `Show all ${total} ${what}`}
    </button>
{/if}

<style>
    button {
        margin-top: var(--space-3);
    }
</style>
