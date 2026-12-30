<script lang="ts">
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtTs } from '#lib/api.js';
    import {
        MEDAL_ICON,
        fmtScore,
        medalWord,
        rankMark,
        scoreDelta,
        sourcesText,
        untilText,
    } from '#lib/gameday.js';
    import type { BoardGameDay, GameDayBoard, GameDayEntry, MeResponse } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import GameDayPlanner from '#lib/components/GameDayPlanner.svelte';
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
</script>

<PageHeader
    title="GameDays"
    sub={days
        ? `${days.length} GameDay${days.length === 1 ? '' : 's'}`
        : 'coordinated experiment campaigns'}
/>

<Panel style="margin-bottom: var(--space-4)" scroll>
    {#if error}
        <State kind="error">Failed to load GameDays: {error}</State>
    {:else if !days}
        <State kind="loading" height={140} />
    {:else if days.length === 0}
        <State kind="empty">
            No GameDays yet. Plan the first one below, or run one with
            <code>tumult gameday run</code>.
        </State>
    {:else}
        <table class="data">
            <thead>
                <tr>
                    <th>Title</th><th>Latest score</th><th>Best</th><th>Change</th><th>
                        Achievements
                    </th><th>Source</th><th>Registered</th><th>By</th>
                </tr>
            </thead>
            <tbody>
                {#each days as d (d.id)}
                    {const s = $derived(scores.get(d.id))}
                    {const change = $derived(scoreDelta(s?.delta))}
                    <tr
                        class="clickable"
                        onclick={onRow(() => (window.location.href = `/gamedays/${d.id}`))}
                    >
                        <td>
                            <a class="row-link" href="/gamedays/{d.id}">{d.name}</a>
                            {#if s?.starts_at}
                                <div class="next" title={s.starts_at}>
                                    Next day {untilText(Date.parse(s.starts_at))}{s.aim
                                        ? ` · aiming for ${s.aim}`
                                        : ''}
                                </div>
                            {/if}
                            <div class="mono id">{d.id}</div>
                        </td>
                        <td>
                            {#if s?.latest}
                                <span class="mono">{fmtScore(s.latest.overall)}</span>
                                <Badge kind="medal" value={medalWord(s.latest.tier)} />
                                {#if s.latest.stopped}<span class="dim">
                                        {s.latest.stopped}
                                    </span>{/if}
                            {:else if s?.active}
                                <span class="dim">running…</span>
                            {:else}
                                <span class="dim">not run yet</span>
                            {/if}
                        </td>
                        <td>
                            {#if s?.best}
                                <span class="mono">{fmtScore(s.best.overall)}</span>
                                {#if s.best.tier}<span aria-hidden="true">
                                        {MEDAL_ICON[s.best.tier]}
                                    </span>{/if}
                            {/if}
                        </td>
                        <td>
                            {#if change.text}<span class="delta {change.cls}">
                                    {change.text}
                                </span>{/if}
                        </td>
                        <td class="mono">
                            {#if s}{s.achievements}/{s.achievements_total}{/if}
                        </td>
                        <td>{sourcesText(s?.sources)}</td>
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
                    <tr>
                        <th>Rank</th><th>Team</th><th>Points</th><th>Passed</th><th>
                            Recovered in time
                        </th><th>GameDays</th>
                    </tr>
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
    <GameDayPlanner {board} onregistered={(id) => (window.location.href = `/gamedays/${id}`)} />
{/if}

<style>
    .id {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
    }
    .next {
        color: var(--accent);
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
</style>
