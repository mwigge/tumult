<script lang="ts">
    import { onMount } from 'svelte';
    import { page } from '$app/state';
    import { api } from '#lib/api.js';
    import { aimOf, authorHref } from '#lib/author.js';
    import CatalogBrowser from '#lib/components/CatalogBrowser.svelte';
    import type { CatalogResponse } from '#lib/types.js';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    let catalog = $state<CatalogResponse | null>(null);
    const aim = $derived(aimOf(page.url.searchParams));
    let loadError = $state<string | null>(null);

    onMount(() => {
        api.catalog()
            .then((c) => (catalog = c))
            .catch((e) => (loadError = String(e)));
    });
</script>

<PageHeader title="Author an experiment" sub="open your own file, or pick a fault" />

<Panel title="You have an experiment file" style="margin-bottom: var(--space-4)">
    <a href={authorHref('/author/new', aim)}>Open or paste your experiment file →</a>
</Panel>

{#if aim.target}
    <p data-testid="author-aim">
        For a test of <b>{aim.target}</b>, pick a fault. The form then has the target filled in.
    </p>
{/if}

{#if loadError}
    <State kind="error">Failed to load the fault catalog: {loadError}</State>
{:else if !catalog}
    <State kind="loading" height={200} />
{:else if catalog.action_count === 0}
    <Panel>
        <State kind="empty">
            The fault catalog is empty: the daemon lists no plugin. The bundled plugins are in the
            binary, and an admin allows more with
            <span class="mono">tumult tools allow-plugin</span>.
        </State>
    </Panel>
{:else}
    <CatalogBrowser domains={catalog.domains} {aim} />
{/if}
