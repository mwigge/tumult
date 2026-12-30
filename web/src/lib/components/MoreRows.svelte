<script lang="ts" module>
    /** How many rows a table of the Resilience page shows before a person asks for all. */
    export const FIRST_ROWS = 15;
    /** A table with only a few more rows shows them all: a button for them costs more than it saves. */
    const FEW_MORE = 5;

    /** Whether a table of `total` rows shows only the first ones at first. */
    export const isLong = (total: number) => total > FIRST_ROWS + FEW_MORE;
</script>

<script lang="ts">
    // The button under a long table that shows every row, and the first ones
    // again. A table that is not long has no button.
    let {
        total,
        what,
        open = $bindable(false),
    }: { total: number; what: string; open?: boolean } = $props();
</script>

{#if isLong(total)}
    <button class="btn" aria-expanded={open} onclick={() => (open = !open)}>
        {open ? `Show the first ${FIRST_ROWS} ${what}` : `Show all ${total} ${what}`}
    </button>
{/if}

<style>
    button {
        margin-top: var(--space-3);
    }
</style>
