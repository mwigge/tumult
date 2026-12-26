<script lang="ts">
    // Why a run of an allowed test waits, or what changed since an admin
    // allowed it, each with what to change, as the daemon says it.
    let { reasons }: { reasons: string[] } = $props();

    const sentence = (text: string) => `${text.charAt(0).toUpperCase()}${text.slice(1)}.`;
</script>

{#if reasons.length > 0}
    <ul>
        {#each reasons as reason (reason)}
            <li>{sentence(reason)}</li>
        {/each}
    </ul>
{/if}

<style>
    ul {
        margin: 0 0 var(--space-2);
        padding-left: var(--space-4);
        overflow-wrap: anywhere;
    }
</style>
