<script lang="ts">
    // The page for an address that is not there, and for a page that broke.
    import { page } from '$app/state';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import State from '#lib/components/State.svelte';

    const missing = $derived(page.status === 404);
</script>

<PageHeader title={missing ? 'Page not found' : 'This page has a problem'} />

<State kind="error" panel action={{ href: '/', label: 'go to the overview' }}>
    {#if missing}
        There is no page at this address. Check the address, or
    {:else}
        Something in Krönika went wrong, not in what you did. Load the page again, or
    {/if}
</State>
