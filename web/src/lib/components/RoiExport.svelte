<script lang="ts">
    // The download of template B_06.01 of the register of information: the
    // functions of the org file as the CSV file an RoI tool takes. When the
    // daemon refuses it, the faults to fix in the org file are listed. A
    // user with environment scopes (`scoped`) is refused the register of
    // every environment, so they get a note in place of the button.
    import { api, ExportRefused } from '#lib/api.js';
    import State from './State.svelte';

    let { lei, scoped = false }: { lei: string; scoped?: boolean } = $props();

    let busy = $state(false);
    let refusal = $state<{ text: string; faults: string[] } | null>(null);

    function save(file: Blob, name: string) {
        const url = URL.createObjectURL(file);
        const a = document.createElement('a');
        a.href = url;
        a.download = name;
        document.body.append(a);
        a.click();
        a.remove();
        // The browser reads the address after the click returns.
        setTimeout(() => URL.revokeObjectURL(url), 10_000);
    }

    async function download() {
        busy = true;
        refusal = null;
        try {
            save(await api.roiB0601(lei), 'b_06.01.csv');
        } catch (e) {
            refusal = { text: String(e), faults: e instanceof ExportRefused ? e.faults : [] };
        } finally {
            busy = false;
        }
    }
</script>

{#if scoped}
    <div class="roi-export dim" data-testid="roi-scoped">
        B_06.01 holds the register of every environment, so only a user with no environment scopes
        downloads it.
    </div>
{:else}
    <div class="roi-export">
        <button class="btn" disabled={busy} onclick={download}>Download B_06.01</button>
        <span class="dim"
            >The functions as template B_06.01 of the register of information (CSV).</span
        >
    </div>
{/if}
{#if refusal}
    <State kind="error">{refusal.text}</State>
    {#if refusal.faults.length > 0}
        <ul class="faults" data-testid="roi-faults">
            {#each refusal.faults as fault, i (i)}
                <li>{fault}</li>
            {/each}
        </ul>
    {/if}
{/if}

<style>
    .roi-export {
        display: flex;
        align-items: center;
        gap: var(--space-3);
        flex-wrap: wrap;
        margin-top: var(--space-3);
    }
    .faults {
        margin: var(--space-2) 0 0;
        padding-left: var(--space-5);
        font-size: var(--font-size-xs);
    }
</style>
