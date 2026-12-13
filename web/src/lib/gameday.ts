// The words and numbers of the GameDay scoreboard: the medal of a score,
// the next medal to reach, and the change since the campaign before. The
// daemon computes the score; this module only says it.

import type { CampaignSource, GameDayScore, Medal, MedalTier } from './types';

/** The medal of each tier as a picture, for a page that celebrates it. */
export const MEDAL_ICON: Readonly<Record<Medal, string>> = {
    gold: '🥇',
    silver: '🥈',
    bronze: '🥉',
};

/** The medals of the daemon, best first, for a page that has no answer of it yet. */
export const DEFAULT_TIERS: readonly MedalTier[] = [
    { tier: 'gold', from: 0.9 },
    { tier: 'silver', from: 0.75 },
    { tier: 'bronze', from: 0.5 },
];

/** The word of a medal, or `no medal` for a score below bronze. */
export function medalWord(tier: Medal | null): string {
    return tier ?? 'no medal';
}

/** A score to two decimals, as `tumult gameday run` prints it. */
export function fmtScore(value: number | null | undefined): string {
    return value === null || value === undefined || Number.isNaN(value) ? '—' : value.toFixed(2);
}

/** A share as a whole percent, or `—` when nothing was measured. */
export function fmtShare(value: number | null | undefined): string {
    return value === null || value === undefined ? '—' : `${Math.round(value * 100)}%`;
}

/**
 * The next medal above `overall` and how far it is, or `null` at gold.
 * `tiers` are best first, as the API sends them.
 */
export function nextMedal(
    overall: number,
    tiers: readonly MedalTier[],
): { tier: Medal; gap: number } | null {
    const above = tiers.filter((t) => overall < t.from);
    const next = above[above.length - 1];
    return next ? { tier: next.tier, gap: next.from - overall } : null;
}

/** What to aim for next, in words: `0.04 to gold`, or that the bar is reached. */
export function goalText(overall: number, tiers: readonly MedalTier[]): string {
    const next = nextMedal(overall, tiers);
    return next ? `${fmtScore(next.gap)} to ${next.tier}` : 'Over the bar: gold';
}

/**
 * The change since the campaign before, signed, and how it reads: `up`,
 * `down` or `flat` (the classes of a delta). Empty for a first campaign.
 */
export function scoreDelta(delta: number | null | undefined): { text: string; cls: string } {
    if (delta === null || delta === undefined || Number.isNaN(delta)) {
        return { text: '', cls: 'flat' };
    }
    const shown = Number(delta.toFixed(2));
    const text = `${shown > 0 ? '+' : shown < 0 ? '−' : '±'}${Math.abs(shown).toFixed(2)}`;
    return { text, cls: shown > 0 ? 'up' : shown < 0 ? 'down' : 'flat' };
}

/** The four parts of the score with their weights, as `ResilienceScore` weighs them. */
export function scoreParts(
    score: GameDayScore,
): { label: string; weight: string; value: string }[] {
    return [
        { label: 'Pass rate', weight: '30%', value: fmtShare(score.pass_rate) },
        { label: 'Recovery in time', weight: '25%', value: fmtShare(score.recovery_compliance) },
        { label: 'Held under load', weight: '25%', value: fmtShare(score.load_impact_tolerance) },
        { label: 'Compliance covered', weight: '20%', value: fmtShare(score.compliance_coverage) },
    ];
}

/**
 * Where a campaign ran, in words: `CLI` for `tumult gameday run`, else
 * `daemon`. A daemon before 3.1.1 sends no source; its campaigns are its own.
 */
export function sourceWord(source: CampaignSource | undefined): string {
    return source === 'cli' ? 'CLI' : 'daemon';
}

/** Where the campaigns of a GameDay ran, in words, or `—` before the first. */
export function sourcesText(sources: readonly CampaignSource[] | undefined): string {
    return sources && sources.length > 0 ? sources.map(sourceWord).join(', ') : '—';
}

/** How the recovery of a step reads in words. */
export const RECOVERY_WORDS: Readonly<Record<string, string>> = {
    within: 'in time',
    late: 'late',
    not_back: 'did not come back',
    not_measured: 'not measured',
    not_watched: '—',
};

/** The place of a team as a medal for the first three, else its number. */
export function rankMark(rank: number): string {
    return rank === 1
        ? MEDAL_ICON.gold
        : rank === 2
          ? MEDAL_ICON.silver
          : rank === 3
            ? MEDAL_ICON.bronze
            : `${rank}`;
}

/**
 * When a planned day is, for a heading: the date and the time span, and how
 * far it is, such as `Thu 17 Dec, 09:00–11:00 · in 7 days`. `now` is for
 * tests.
 */
export function whenText(startsAt: string, durationMin?: number, now = Date.now()): string {
    const start = new Date(startsAt);
    if (Number.isNaN(start.getTime())) return startsAt;
    const day = start.toLocaleDateString(undefined, {
        weekday: 'short',
        day: 'numeric',
        month: 'short',
        year: start.getFullYear() === new Date(now).getFullYear() ? undefined : 'numeric',
    });
    const time = (d: Date) =>
        d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
    const span = durationMin
        ? `${time(start)}–${time(new Date(start.getTime() + durationMin * 60_000))}`
        : time(start);
    return `${day}, ${span} · ${untilText(start.getTime(), durationMin, now)}`;
}

/** How far a day is: `in 3 days`, `in 2 h`, `today, on now`, or `was 5 days ago`. */
export function untilText(startMs: number, durationMin = 0, now = Date.now()): string {
    const ahead = startMs - now;
    const endMs = startMs + durationMin * 60_000;
    if (ahead <= 0 && now < endMs) return 'on now';
    const abs = Math.abs(ahead);
    const hours = Math.round(abs / 3_600_000);
    const days = Math.round(abs / 86_400_000);
    const amount =
        abs < 3_600_000
            ? `${Math.max(1, Math.round(abs / 60_000))} min`
            : abs < 36 * 3_600_000
              ? `${hours} h`
              : `${days} days`;
    return ahead > 0 ? `in ${amount}` : `was ${amount} ago`;
}

/** The clock time of an agenda item, `at_min` minutes after the start. */
export function agendaTime(startsAt: string | undefined, atMin: number): string {
    const start = startsAt ? new Date(startsAt) : null;
    if (!start || Number.isNaN(start.getTime())) return `+${atMin} min`;
    return new Date(start.getTime() + atMin * 60_000).toLocaleTimeString(undefined, {
        hour: '2-digit',
        minute: '2-digit',
    });
}
