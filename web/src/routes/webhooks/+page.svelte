<script lang="ts">
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtTs } from '#lib/api.js';
    import type { MeResponse, Webhook } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    let me = $state<MeResponse | null>(null);
    let hooks = $state<Webhook[] | null>(null);
    // The event names a webhook can take, from the daemon.
    let knownEvents = $state<string[]>([]);
    let error = $state<string | null>(null);

    // Create form.
    let newName = $state('');
    let newUrl = $state('');
    let newEvents = $state('');
    let createError = $state<string | null>(null);
    // Shown once after creating — the HMAC secret is never retrievable again.
    let oneTime = $state<{ name: string; secret: string } | null>(null);
    let creating = $state(false);

    // Row actions.
    let deleteArmedId = $state<string | null>(null);
    let rowError = $state<string | null>(null);
    let busy = $state(false);

    // Admin-only (the server enforces 403 regardless); open local mode lets
    // anyone in.
    const isAdmin = $derived(me ? !me.auth_required || me.role === 'admin' : false);

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
    });

    $effect(() => {
        if (!isAdmin || hooks !== null) return;
        refresh();
    });

    async function refresh() {
        try {
            const r = await api.webhooks();
            hooks = r.webhooks;
            knownEvents = r.known_events ?? [];
            error = null;
        } catch (e) {
            if (!hooks) error = String(e);
        }
    }

    // A webhook stored before the names were checked may hold a name that
    // no event has: it is shown, marked, and never sent.
    function eventsText(events: string[]): string {
        if (events.length === 0) return 'all';
        return events
            .map((name) =>
                knownEvents.length === 0 || knownEvents.includes(name)
                    ? name
                    : `${name} (no such event)`,
            )
            .join(', ');
    }

    async function act(fn: () => Promise<unknown>) {
        if (busy) return;
        busy = true;
        rowError = null;
        try {
            await fn();
            await refresh();
        } catch (e) {
            rowError = String(e);
        } finally {
            busy = false;
        }
    }

    const toggleEnabled = (w: Webhook) => act(() => api.setWebhookEnabled(w.id, !w.enabled));

    function confirmDelete(w: Webhook) {
        if (deleteArmedId !== w.id) {
            deleteArmedId = w.id;
            setTimeout(() => {
                if (deleteArmedId === w.id) deleteArmedId = null;
            }, 5000);
            return;
        }
        deleteArmedId = null;
        act(() => api.deleteWebhook(w.id));
    }

    async function create() {
        if (creating) return;
        creating = true;
        createError = null;
        oneTime = null;
        try {
            const events = newEvents
                .split(',')
                .map((s) => s.trim())
                .filter((s) => s !== '');
            const r = await api.createWebhook({ name: newName.trim(), url: newUrl.trim(), events });
            oneTime = { name: r.name, secret: r.secret };
            newName = '';
            newUrl = '';
            newEvents = '';
            await refresh();
        } catch (e) {
            createError = String(e);
        } finally {
            creating = false;
        }
    }
</script>

<PageHeader
    title="Webhooks"
    sub={hooks
        ? `${hooks.length} sink${hooks.length === 1 ? '' : 's'}`
        : 'signed run-event notifications'}
/>

{#if me && !isAdmin}
    <Panel>
        <State kind="empty">
            Only an admin can manage webhooks{me.role ? `, and your role is ${me.role}` : ''}. Ask
            an admin to do it, or to change your role.
        </State>
    </Panel>
{:else}
    <Panel style="margin-bottom: var(--space-4)" scroll>
        {#if error}
            <State kind="error">Failed to load webhooks: {error}</State>
        {:else if !hooks}
            <State kind="loading" height={120} />
        {:else if hooks.length === 0}
            <State kind="empty">No webhooks — create one below to receive signed run events.</State>
        {:else}
            <table class="data">
                <thead>
                    <tr>
                        <th>Name</th><th>URL</th><th>Events</th><th>Status</th><th>Created</th><th
                        ></th>
                    </tr>
                </thead>
                <tbody>
                    {#each hooks as w (w.id)}
                        <tr>
                            <td>{w.name}</td>
                            <td class="mono dim">{w.url}</td>
                            <td>{eventsText(w.events)}</td>
                            <td>
                                <Badge kind="switch" value={w.enabled ? 'enabled' : 'disabled'} />
                            </td>
                            <td title={fmtTs(w.created_at_ns)}>{fmtAgo(w.created_at_ns)}</td>
                            <td>
                                <div class="actions">
                                    <button
                                        class="btn"
                                        onclick={() => toggleEnabled(w)}
                                        disabled={busy}
                                    >
                                        {w.enabled ? 'Disable' : 'Enable'}
                                    </button>
                                    <button
                                        class="btn danger"
                                        onclick={() => confirmDelete(w)}
                                        disabled={busy}
                                    >
                                        {deleteArmedId === w.id ? 'Confirm?' : 'Delete'}
                                    </button>
                                </div>
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
            {#if rowError}<State kind="error" style="margin-top: var(--space-2)">
                    {rowError}
                </State>{/if}
        {/if}
    </Panel>

    <Panel title="New webhook">
        <form
            class="create"
            onsubmit={(e) => {
                e.preventDefault();
                create();
            }}
        >
            <label>
                Name
                <input
                    type="text"
                    bind:value={newName}
                    placeholder="ci sink"
                    autocomplete="off"
                    required
                />
            </label>
            <label>
                URL (https)
                <input
                    type="text"
                    bind:value={newUrl}
                    placeholder="https://hooks.example.com/endpoint"
                    required
                />
            </label>
            <label>
                Events (optional)
                <input
                    type="text"
                    bind:value={newEvents}
                    placeholder="comma-separated; empty = all"
                />
            </label>
            <div>
                <button
                    class="primary"
                    type="submit"
                    disabled={creating || !newName.trim() || !newUrl.trim()}
                >
                    {creating ? 'Creating…' : 'Create webhook'}
                </button>
            </div>
        </form>
        {#if knownEvents.length > 0}
            <div class="hint" data-testid="webhook-event-names">
                Event names: <span class="mono">{knownEvents.join(', ')}</span>
            </div>
        {/if}
        <div class="hint">
            Payloads are signed X-Tumult-Signature (HMAC-SHA256). A receiver that is down never
            blocks a run: Tumult tries again, then sets the event aside.
        </div>
        {#if createError}<State kind="error" style="margin-top: var(--space-3)">
                {createError}
            </State>{/if}
        {#if oneTime}
            <div class="onetime">
                Signing secret for <b>{oneTime.name}</b> — shown once, never stored in the UI:
                <div class="mono pw">{oneTime.secret}</div>
            </div>
        {/if}
    </Panel>
{/if}

<style>
    .btn {
        white-space: nowrap;
    }
    .dim {
        max-width: 300px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .create {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
        gap: var(--space-3) var(--space-5);
        align-items: end;
    }
    .create label {
        display: flex;
        flex-direction: column;
        gap: var(--space-1);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    .hint {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin-top: var(--space-3);
    }
    .onetime {
        margin-top: var(--space-4);
        border: var(--border-width-sm) solid var(--warn);
        border-radius: var(--radius-xl);
        padding: var(--space-3);
        font-size: var(--font-size-md);
    }
    .pw {
        font-size: var(--font-size-xl);
        user-select: all;
        margin-top: var(--space-2);
    }
</style>
