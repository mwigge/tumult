<script lang="ts">
    // The scoreboard of one GameDay: the score of the latest finished
    // campaign with its medal, the next medal to reach and the change since
    // the campaign before; the achievements; and every campaign with its
    // score. The daemon computes all of it from the runs of each campaign,
    // also of a campaign that `tumult gameday run` ran.
    import { fmtAgo, fmtTs } from '#lib/api.js';
    import {
        MEDAL_ICON,
        RECOVERY_WORDS,
        fmtScore,
        goalText,
        medalWord,
        scoreDelta,
        scoreParts,
        sourceWord,
    } from '#lib/gameday.js';
    import type { GameDayScoreboard } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import Panel from './Panel.svelte';
    import State from './State.svelte';
    import StatusBadge from './StatusBadge.svelte';

    let { board }: { board: GameDayScoreboard } = $props();

    const finished = $derived(board.campaigns.filter((c) => c.score !== null));
    const latest = $derived(finished[0] ?? null);
    const best = $derived(finished.find((c) => c.best) ?? null);
    const earnedCount = $derived(board.achievements.filter((a) => a.earned).length);
    const titles = $derived(new Map(board.achievements.map((a) => [a.id, a.title])));
    const delta = $derived(scoreDelta(latest?.delta));
    // The marks of the medals on the bar of the score, lowest first.
    const marks = $derived([...board.tiers].reverse());
</script>

<Panel title="Scoreboard" style="margin-bottom: var(--space-4)">
    {#if !latest || !latest.score}
        <State kind="empty">
            No score yet. Run the GameDay to set the first one: {board.tiers
                .map((t) => `${t.tier} from ${fmtScore(t.from)}`)
                .join(', ')}.
        </State>
    {:else}
        <div class="hero" data-testid="gameday-score">
            <div class="medal" aria-hidden="true">
                {latest.tier ? MEDAL_ICON[latest.tier] : '🎯'}
            </div>
            <div class="headline">
                <div class="label">Latest score</div>
                <div class="row">
                    <span class="value mono">{fmtScore(latest.score.overall)}</span>
                    <Badge big kind="medal" value={medalWord(latest.tier)} />
                    {#if latest.best && finished.length > 1}
                        <Badge kind="medal" value="gold" label="Best yet" />
                    {/if}
                    {#if delta.text}
                        <span class="delta {delta.cls}" title="since the campaign before">
                            {delta.text}
                        </span>
                    {/if}
                </div>
                <div class="goal">
                    {#if latest.stopped}{latest.stopped} ·{/if}
                    {goalText(latest.score.overall, board.tiers)}
                    {#if best && !latest.best}
                        · best {fmtScore(best.score?.overall)}
                    {/if}
                    · {latest.env ?? sourceWord(latest.source)} · {latest.ended_at_ns
                        ? fmtAgo(latest.ended_at_ns)
                        : ''}
                </div>
                <div
                    class="bar"
                    role="meter"
                    aria-label="Score against the bar"
                    aria-valuemin="0"
                    aria-valuemax="1"
                    aria-valuenow={latest.score.overall}
                >
                    <div
                        class="fill {latest.tier ?? 'none'}"
                        style="width: {Math.min(100, latest.score.overall * 100)}%"
                    ></div>
                    {#each marks as mark (mark.tier)}
                        <span
                            class="mark"
                            style="left: {mark.from * 100}%"
                            title="{mark.tier} from {fmtScore(mark.from)}"
                        ></span>
                    {/each}
                </div>
            </div>
            <dl class="parts">
                {#each scoreParts(latest.score) as part (part.label)}
                    <div>
                        <dt>{part.label} <span class="weight">{part.weight}</span></dt>
                        <dd class="mono">{part.value}</dd>
                    </div>
                {/each}
            </dl>
        </div>

        {#if latest.steps.length > 0}
            <table class="data steps">
                <thead>
                    <tr><th>Step</th><th>Team</th><th>Verdict</th><th>Recovery</th></tr>
                </thead>
                <tbody>
                    {#each latest.steps as step (step.run_id)}
                        <tr>
                            <td>
                                <a href="/runs/{step.run_id}">
                                    {step.experiment ?? step.run_id.slice(0, 8)}
                                </a>
                            </td>
                            <td>{step.team}</td>
                            <td><Badge kind="verdict" value={step.verdict} /></td>
                            <td>
                                {RECOVERY_WORDS[step.recovery] ?? step.recovery}
                                {#if step.recovery_s !== null}
                                    <span class="dim mono">
                                        {step.recovery_s.toFixed(1)}s / {step.target_s}s
                                    </span>
                                {/if}
                            </td>
                        </tr>
                    {/each}
                </tbody>
            </table>
        {/if}
    {/if}
</Panel>

<Panel
    title={`Achievements — ${earnedCount} of ${board.achievements.length}`}
    style="margin-bottom: var(--space-4)"
>
    <ul class="achievements">
        {#each board.achievements as a (a.id)}
            <li class={{ earned: a.earned }} data-testid="achievement">
                <span class="icon" aria-hidden="true">{a.earned ? '🏆' : '🔒'}</span>
                <div>
                    <div class="title">
                        {a.title}
                        {#if a.times > 1}<span class="dim">×{a.times}</span>{/if}
                    </div>
                    <div class="how">
                        {a.how}
                        {#if a.earned && a.first_at_ns}
                            <span title={fmtTs(a.first_at_ns)}>
                                First earned {fmtAgo(a.first_at_ns)}.
                            </span>
                        {/if}
                    </div>
                </div>
            </li>
        {/each}
    </ul>
</Panel>

{#if board.campaigns.length > 0}
    <Panel title="Campaign history" style="margin-bottom: var(--space-4)" scroll>
        <table class="data">
            <thead>
                <tr>
                    <th>Campaign</th><th>Ended</th><th>Environment</th><th>Source</th><th>
                        Score
                    </th><th>Medal</th><th>Change</th><th>Earned</th>
                </tr>
            </thead>
            <tbody>
                {#each board.campaigns as c (c.run_id)}
                    {const change = $derived(scoreDelta(c.delta))}
                    <tr data-testid="campaign-row">
                        <td><a class="mono" href="/runs/{c.run_id}">{c.run_id.slice(0, 8)}</a></td>
                        <td>
                            {#if c.ended_at_ns}
                                <span title={fmtTs(c.ended_at_ns)}>{fmtAgo(c.ended_at_ns)}</span>
                            {:else}
                                <StatusBadge status={c.state} />
                            {/if}
                        </td>
                        <td>{c.env ?? '—'}</td>
                        <td>{sourceWord(c.source)}</td>
                        <td class="mono">
                            {fmtScore(c.score?.overall)}
                            {#if c.best && finished.length > 1}<span title="best yet">★</span>{/if}
                        </td>
                        <td>
                            {#if c.score}<Badge kind="medal" value={medalWord(c.tier)} />{/if}
                            {#if c.stopped}<span class="dim">{c.stopped}</span>{/if}
                        </td>
                        <td>
                            {#if change.text}<span class="delta {change.cls}">
                                    {change.text}
                                </span>{/if}
                        </td>
                        <td>{c.earned.map((id) => titles.get(id) ?? id).join(', ')}</td>
                    </tr>
                {/each}
            </tbody>
        </table>
    </Panel>
{/if}

<style>
    .hero {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--space-5);
    }
    .medal {
        font-size: var(--font-size-4xl);
        line-height: var(--line-height-tight);
    }
    .headline {
        flex: 1 1 280px;
        min-width: 0;
    }
    .label {
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-md);
        margin-bottom: var(--space-1);
    }
    .row {
        display: flex;
        align-items: center;
        flex-wrap: wrap;
        gap: var(--space-2);
    }
    .value {
        font-size: var(--font-size-4xl);
        font-weight: var(--font-weight-strong);
    }
    .goal {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin: var(--space-1) 0 var(--space-2);
    }
    .bar {
        position: relative;
        height: var(--space-2);
        background: var(--bg-raised);
        border-radius: var(--radius-pill);
    }
    .fill {
        height: 100%;
        border-radius: var(--radius-pill);
        background: var(--fail);
    }
    .fill.gold {
        background: var(--ok);
    }
    .fill.silver,
    .fill.bronze {
        background: var(--warn);
    }
    .mark {
        position: absolute;
        top: calc(-1 * var(--space-0-5));
        bottom: calc(-1 * var(--space-0-5));
        width: var(--border-width-md);
        background: var(--text-faint);
    }
    .parts {
        display: grid;
        grid-template-columns: repeat(2, minmax(140px, 1fr));
        gap: var(--space-2) var(--space-5);
        margin: 0;
    }
    .parts dt {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .parts dd {
        margin: 0;
        font-size: var(--font-size-xl);
    }
    .weight,
    .dim {
        color: var(--text-faint);
    }
    .steps {
        margin-top: var(--space-4);
    }
    .achievements {
        list-style: none;
        margin: 0;
        padding: 0;
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
        gap: var(--space-3);
    }
    .achievements li {
        display: flex;
        gap: var(--space-2);
        padding: var(--space-2) var(--space-3);
        border: var(--border-width-sm) solid var(--border);
        border-radius: var(--radius-xl);
        color: var(--text-dim);
    }
    .achievements li.earned {
        color: var(--text);
        border-color: var(--ok);
    }
    .icon {
        font-size: var(--font-size-2xl);
    }
    .title {
        font-weight: var(--font-weight-strong);
    }
    .how {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
</style>
