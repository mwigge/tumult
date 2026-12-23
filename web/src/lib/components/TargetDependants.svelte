<script lang="ts">
    // What the Star Map knows to depend on the targets of a plan. It loads on
    // its own, so a map that is slow or fails leaves the plan above it alone.
    // A target that is not on the map gets no line and no link.
    import { api } from '#lib/api.js';
    import { dependsText, mapHref, sameText, throughText } from '#lib/blast-radius.js';
    import State from '#lib/components/State.svelte';
    import { KIND_NAME } from '#lib/starmap/style.js';
    import type { MapDependants } from '#lib/types.js';

    let { targets, env }: { targets: string[]; env?: string } = $props();

    let answer = $state<MapDependants | null>(null);
    let failed = $state(false);

    // One text, so a parent that gives an equal list again asks nothing.
    const asked = $derived(JSON.stringify(targets));

    $effect(() => {
        const names = JSON.parse(asked) as string[];
        const place = env;
        let stale = false;
        answer = null;
        failed = false;
        if (names.length > 0) {
            api.mapDependants(names, place)
                .then((a) => {
                    if (!stale) answer = a;
                })
                .catch(() => {
                    if (!stale) failed = true;
                });
        }
        return () => {
            stale = true;
        };
    });

    const known = $derived(
        (answer?.targets ?? [])
            .filter((t) => t.nodes.length > 0)
            .map((t) => {
                const felt = t.nodes.filter((n) => n.total > 0);
                return { ...t, shown: felt.length > 0 ? felt : t.nodes.slice(0, 1) };
            }),
    );
    // A map of one environment leaves out what names none.
    const everywhere = $derived(
        Boolean(env) && known.some((t) => t.shown.some((n) => n.map_env === null)),
    );
</script>

{#if targets.length > 0 && !answer}
    <div class="dependants" data-testid="map-dependants">
        <h3>What may feel it</h3>
        {#if failed}
            <State kind="error">
                The Star Map did not answer, so what depends on the target is not shown.
            </State>
        {:else}
            <div class="hint" role="status">Reading the Star Map…</div>
        {/if}
    </div>
{:else if answer && known.length > 0}
    <div class="dependants" data-testid="map-dependants">
        <h3>What may feel it</h3>
        {#each known as t (t.target)}
            {@const same = sameText(t.target, t.nodes)}
            {#each t.shown as node (node.id)}
                <p>{dependsText(t.target, node)}</p>
                {#if node.dependants.length > 0}
                    <ul>
                        {#each node.dependants as one (one.id)}
                            <li>
                                <span class="mono">{one.label}</span>
                                <span class="meta">{KIND_NAME[one.kind]}, {throughText(one)}</span>
                            </li>
                        {/each}
                    </ul>
                {/if}
                {#if node.total > node.dependants.length}
                    <p class="hint">And {node.total - node.dependants.length} more.</p>
                {/if}
                {#if node.beyond_the_view > 0}
                    <p class="hint">
                        {node.beyond_the_view} of them {node.beyond_the_view === 1 ? 'is' : 'are'} more
                        than 4 steps away, so the map may not show {node.beyond_the_view === 1
                            ? 'it'
                            : 'them'}.
                    </p>
                {/if}
                <p>
                    <a href={mapHref(node)}>
                        Open the blast radius{known.length > 1 || t.shown.length > 1
                            ? ` of ${node.id}`
                            : ''} on the Star Map
                    </a>
                </p>
            {/each}
            {#if same}
                <p class="hint">{same}</p>
            {/if}
        {/each}
        <p class="hint">
            From the Star Map of the last 7 days, which knows only what telemetry and declared files
            say.{answer.truncated ? ' It was read in part, so there may be more.' : ''}{everywhere
                ? ' The link shows every environment, because a part of this names none.'
                : ''}
        </p>
    </div>
{/if}

<style>
    p {
        margin: var(--space-1) 0;
        font-size: var(--font-size-md);
        overflow-wrap: anywhere;
    }
    p.hint {
        font-size: var(--font-size-xs);
    }
    ul {
        margin: var(--space-1) 0;
        padding-left: var(--space-6);
    }
    li {
        padding: var(--space-1) 0;
        font-size: var(--font-size-md);
    }
    .meta {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin-left: var(--space-2);
    }
    h3 {
        font-size: var(--font-size-xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-md);
        color: var(--text-dim);
        margin: var(--space-3) 0 var(--space-1);
    }
</style>
