<script lang="ts">
    // What the approval of a waiting run binds besides its plan: each tool
    // with its digest in short form, and each change since the request.
    import { fmtTs } from '#lib/api.js';
    import { shortDigest } from '#lib/approval.js';

    let {
        tools,
        binding,
        changes = [],
    }: {
        tools: Record<string, string> | null;
        /** Over 1 when a change bound the request again. */
        binding: number;
        changes?: { at_ns: number; what: string }[];
    } = $props();

    const named = $derived(Object.entries(tools ?? {}));
</script>

{#if binding > 1}
    <div class="changed" role="status" data-testid="request-changed">
        This request changed after the run was asked for. Read it again before you decide.
        {#if changes.length > 0}
            <ul>
                {#each changes as change, i (i)}
                    <li><span class="mono">{fmtTs(change.at_ns)}</span> {change.what}</li>
                {/each}
            </ul>
        {:else}
            The page of the run says what changed.
        {/if}
    </div>
{/if}
{#if tools === null}
    <p class="none">
        An older version stored this request, so it lists no tools. The approval binds the tools of
        that moment.
    </p>
{:else if named.length === 0}
    <p class="none">The plan uses no tool that has a digest.</p>
{:else}
    <ul class="tools" aria-label="Tools the approval binds" data-testid="bound-tools">
        {#each named as [name, digest] (name)}
            <li>
                <span>{name}</span> <span class="mono" title={digest}>{shortDigest(digest)}</span>
            </li>
        {/each}
    </ul>
{/if}

<style>
    .changed {
        color: var(--warn);
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
        margin-bottom: var(--space-3);
    }
    .changed ul,
    .tools {
        margin: var(--space-1) 0 0;
        padding-left: var(--space-4);
    }
    .tools,
    .none {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
        margin: 0 0 var(--space-3);
    }
</style>
