// The words and numbers of the GameDay scoreboard: the medal of a score,
// the next medal to reach, and the change since the campaign before. The
// daemon computes the score; this module only says it.

import type { GameDayScore, Medal, MedalTier } from './types';

/** The medal of each tier as a picture, for a page that celebrates it. */
export const MEDAL_ICON: Readonly<Record<Medal, string>> = {
    gold: '🥇',
    silver: '🥈',
    bronze: '🥉',
};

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
