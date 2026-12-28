<script lang="ts">
    // The links of one incident, and for an Operator the form that adds one.
    // `onchange` reads the incident again after a change.
    import { api } from '#lib/api.js';
    import { LINK_KINDS, LINK_NOTE, LINK_TARGET_HINTS, addedText } from '#lib/incidents.js';
    import type { IncidentLink, IncidentLinkKind } from '#lib/types.js';
    import IncidentLinks from '#lib/components/IncidentLinks.svelte';
    import Panel from '#lib/components/Panel.svelte';

    let {
        lei,
        reference,
        links,
        canLink,
        first = 'test',
        onchange,
    }: {
        /** The legal entity of the incident, or `tool:` and its connector. */
        lei: string;
        reference: string;
        links: IncidentLink[];
        canLink: boolean;
        /** The kind of link that the form starts with. */
        first?: IncidentLinkKind;
        onchange: () => Promise<void>;
    } = $props();

    // svelte-ignore state_referenced_locally
    let kind = $state<IncidentLinkKind>(first);
    let target = $state('');
    let changing = $state(false);
    let linkText = $state<string | null>(null);

    async function change(work: () => Promise<string>) {
        changing = true;
        try {
            linkText = await work();
            await onchange();
        } catch (e) {
            linkText = String(e);
        } finally {
            changing = false;
        }
    }

    const addLink = () =>
        change(async () => {
            const answer = await api.addIncidentLink(lei, reference, kind, target.trim());
            target = '';
            return addedText(answer.added, answer.warnings);
        });

    const removeLink = (link: IncidentLink) =>
        change(async () => {
            await api.removeIncidentLink(lei, reference, link.kind, link.target);
            return `Removed the ${link.kind} link ${link.target}.`;
        });
</script>

<Panel title="Links" tag="section">
    <IncidentLinks {links} {lei} onremove={canLink ? removeLink : undefined} busy={changing} />
    {#if canLink}
        <form
            class="add-link"
            data-testid="link-form"
            onsubmit={(e) => {
                e.preventDefault();
                addLink();
            }}
        >
            <label>
                Kind
                <select bind:value={kind}>
                    {#each LINK_KINDS as each (each)}
                        <option value={each}>{each}</option>
                    {/each}
                </select>
            </label>
            <label>
                Target
                <input
                    type="text"
                    bind:value={target}
                    placeholder={LINK_TARGET_HINTS[kind]}
                    autocomplete="off"
                />
            </label>
            <div>
                <button class="primary" type="submit" disabled={changing || !target.trim()}>
                    Add link
                </button>
            </div>
        </form>
        {#if linkText}
            <p class="line said" data-testid="link-said">{linkText}</p>
        {/if}
    {:else}
        <p class="line said" data-testid="link-note">{LINK_NOTE}</p>
    {/if}
</Panel>

<style>
    .line {
        margin: 0;
        font-size: var(--font-size-xs);
    }
    .said {
        margin-top: var(--space-3);
        color: var(--text-dim);
    }
    .add-link {
        display: grid;
        grid-template-columns: max-content minmax(0, 1fr) max-content;
        gap: var(--space-2) var(--space-3);
        align-items: end;
        margin-top: var(--space-3);
    }
    .add-link label {
        display: flex;
        flex-direction: column;
        gap: var(--space-1);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
</style>
