<script lang="ts">
    // The download links of the DORA exports for an auditor: the OSCAL
    // results of the legal entity on show, and the catalogue of the
    // registry as Tumult JSON and as OSCAL. The daemon names each file.
    import { doraExportLinks } from '#lib/dora-exports.js';

    let { lei }: { lei: string } = $props();

    const links = $derived(doraExportLinks(lei));
</script>

<div class="dora-exports" data-testid="dora-exports">
    <span class="dim">Files for auditors:</span>
    <ul>
        {#each links as link (link.href)}
            <li><a href={link.href} download>{link.label}</a></li>
        {/each}
    </ul>
</div>

<style>
    .dora-exports {
        display: flex;
        align-items: baseline;
        gap: var(--space-3);
        flex-wrap: wrap;
        margin-top: var(--space-2);
    }
    ul {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-3);
        margin: 0;
        padding: 0;
        list-style: none;
    }
</style>
