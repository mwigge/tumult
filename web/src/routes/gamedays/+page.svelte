<script lang="ts">
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtTs } from '#lib/api.js';
    import { MEDAL_ICON, fmtScore, medalWord, rankMark, scoreDelta } from '#lib/gameday.js';
    import type { BoardGameDay, GameDayBoard, GameDayEntry, MeResponse } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import { onRow } from '#lib/rows.js';

    let me = $state<MeResponse | null>(null);
    let days = $state<GameDayEntry[] | null>(null);
    let error = $state<string | null>(null);
    // The scores of every GameDay and the team leaderboard; `null` until it
    // loads or when it cannot, and the list stays.
    let board = $state<GameDayBoard | null>(null);
    const scores = $derived(
        new Map<string, BoardGameDay>(board?.gamedays.map((d) => [d.id, d]) ?? []),
    );

    // Register form: the campaign TOON plus its experiment TOONs as a JSON
    // map of the campaign's path strings to TOON text.
    let toon = $state('');
    let experiments = $state('');
    let registerError = $state<string | null>(null);
    let registering = $state(false);

    // Registration is operator-level; the list is open to every role.
    const canMutate = $derived(
        me ? !me.auth_required || (me.authenticated && !!me.role && me.role !== 'viewer') : false,
    );

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
        refresh();
    });

    async function refresh() {
        try {
            const r = await api.gamedays();
            days = r.gamedays;
            error = null;
        } catch (e) {
            if (!days) error = String(e);
        }
        try {
            const b = await api.gamedayBoard();
            // A daemon before the scores answers without them.
            board = Array.isArray(b.teams) && Array.isArray(b.gamedays) ? b : null;
        } catch {
            // The scores are best-effort; the list stays.
        }
    }

    async function register() {
        if (registering) return;
        registering = true;
        registerError = null;
        try {
            let map: Record<string, string>;
            try {
                map = experiments.trim() === '' ? {} : JSON.parse(experiments);
            } catch {
                throw new Error(
                    'experiments must be a JSON object, e.g. {"pg-pause.toon": "title: …"}',
                );
            }
            const r = await api.validateGameday(toon, map);
            toon = '';
            experiments = '';
            await refresh();
            window.location.href = `/gamedays/${r.gameday_registry_id}`;
        } catch (e) {
            registerError = String(e);
        } finally {
            registering = false;
        }
    }
</script>

<PageHeader
    title="GameDays"
    sub={days
        ? `${days.length} GameDay${days.length === 1 ? '' : 's'}`
        : 'coordinated experiment campaigns'}
/>

<Panel style="margin-bottom: var(--space-4)" scroll>
    {#if error}
        <State kind="error">Failed to load gamedays: {error}</State>
    {:else if !days}
        <State kind="loading" height={140} />
    {:else if days.length === 0}
        <State kind="empty">No gamedays registered yet — register one below.</State>
    {:else}
        <table class="data">
            <thead>
                <tr
                    ><th>Title</th><th>Latest score</th><th>Best</th><th>Change</th><th
                        >Achievements</th
                    ><th>Registered</th><th>By</th></tr
                >
            </thead>
            <tbody>
                {#each days as d (d.id)}
                    {@const s = scores.get(d.id)}
                    {@const change = scoreDelta(s?.delta)}
                    <tr
                        class="clickable"
                        onclick={onRow(() => (window.location.href = `/gamedays/${d.id}`))}
                    >
                        <td
                            ><a class="row-link" href="/gamedays/{d.id}">{d.name}</a>
                            <div class="mono id">{d.id}</div></td
                        >
                        <td>
                            {#if s?.latest}
                                <span class="mono">{fmtScore(s.latest.overall)}</span>
                                <Badge kind="medal" value={medalWord(s.latest.tier)} />
                            {:else if s?.active}
                                <span class="dim">running…</span>
                            {:else}
                                <span class="dim">not run yet</span>
                            {/if}
                        </td>
                        <td>
                            {#if s?.best}
                                <span class="mono">{fmtScore(s.best.overall)}</span>
                                {#if s.best.tier}<span aria-hidden="true"
                                        >{MEDAL_ICON[s.best.tier]}</span
                                    >{/if}
                            {/if}
                        </td>
                        <td>
                            {#if change.text}<span class="delta {change.cls}">{change.text}</span
                                >{/if}
                        </td>
                        <td class="mono">
                            {#if s}{s.achievements}/{s.achievements_total}{/if}
                        </td>
                        <td title={fmtTs(d.registered_at_ns)}>{fmtAgo(d.registered_at_ns)}</td>
                        <td>{d.registered_by ?? '—'}</td>
                    </tr>
                {/each}
            </tbody>
        </table>
    {/if}
</Panel>

{#if board}
    <Panel title="Team leaderboard" style="margin-bottom: var(--space-4)" scroll>
        {#if board.teams.length === 0}
            <State kind="empty">
                No points yet. Every step of a finished campaign scores for the team that owns its
                experiment in the org file.
            </State>
        {:else}
            <table class="data" data-testid="leaderboard">
                <thead>
                    <tr
                        ><th>Rank</th><th>Team</th><th>Points</th><th>Passed</th><th
                            >Recovered in time</th
                        ><th>GameDays</th></tr
                    >
                </thead>
                <tbody>
                    {#each board.teams as t (t.team)}
                        <tr>
                            <td class="rank">{rankMark(t.rank)}</td>
                            <td>{t.team}</td>
                            <td class="mono points">{t.points}</td>
                            <td class="mono">{t.passed}/{t.steps}</td>
                            <td class="mono">{t.recovered_in_time}</td>
                            <td class="mono">{t.gamedays}</td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
        <p class="hint">
            A step that comes to a verdict scores {board.points.played}, {board.points.passed} more when
            it passes and {board.points.recovered_in_time} more when its target is back in time.
        </p>
    </Panel>
{/if}

{#if canMutate}
    <Panel title="Register a gameday">
        <form
            onsubmit={(e) => {
                e.preventDefault();
                register();
            }}
        >
            <label>
                Campaign TOON
                <textarea
                    rows="8"
                    bind:value={toon}
                    placeholder="title: Q3 drill&#10;experiments[1]:&#10;  - path: cpu-stress.toon&#10;    compliance_maps[0]:"
                    required></textarea>
            </label>
            <label>
                Experiment TOONs (JSON map of path → TOON)
                <textarea
                    rows="6"
                    bind:value={experiments}
                    placeholder={'{"cpu-stress.toon": "title: cpu stress\\nmethod[1]:\\n  - name: stress\\n    activity_type: action\\n    provider:\\n      type: native\\n      plugin: stress\\n      function: cpu"}'}
                ></textarea>
            </label>
            <div>
                <button class="primary" type="submit" disabled={registering || !toon.trim()}>
                    {registering ? 'Registering…' : 'Validate and register'}
                </button>
            </div>
        </form>
        {#if registerError}<State kind="error" style="margin-top: var(--space-3)">
                {registerError}
            </State>{/if}
    </Panel>
{/if}

<style>
    .id {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
    }
    .rank {
        font-size: var(--font-size-xl);
    }
    .points {
        font-weight: var(--font-weight-strong);
    }
    .hint {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin: var(--space-3) 0 0;
    }
    form {
        display: flex;
        flex-direction: column;
        gap: var(--space-3);
    }
    label {
        display: flex;
        flex-direction: column;
        gap: var(--space-1);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    textarea {
        background: var(--bg-raised);
        border: var(--border-width-sm) solid var(--border-input);
        color: var(--text);
        border-radius: var(--radius-xl);
        padding: var(--space-2) var(--space-3);
        font-family: var(--mono, monospace);
        font-size: var(--font-size-xs);
        resize: vertical;
    }
    form div {
        margin-top: var(--space-1);
    }
</style>
