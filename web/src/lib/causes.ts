// The causes of an incident: what the page says of the read of a text.

import type { CauseProposal, CausesRead } from './types';

/** The part of the guide on causes. */
export const CAUSES_GUIDE_URL =
    'https://tumult.rs/guides/odd-behaviour.html#read-the-cause-from-a-post-mortem';

/** What the read of a text found, with `open` proposals left to answer. */
export function foundText(read: CausesRead, open: number): string {
    if (read.proposals.length === 0) {
        return 'Tumult found no words it knows in the text. Name what went wrong below.';
    }
    if (open === 0) return 'You answered every proposal of the text.';
    return 'Did this happen? Confirm only what is true.';
}

/** Why a symptom is proposed. */
export function proposedNote(proposal: CauseProposal): string {
    const words = proposal.words.map((word) => `"${word}"`).join(', ');
    const place = proposal.under_a_cause ? ', in the part on the cause' : '';
    const often = proposal.sentences > 1 ? ` in ${proposal.sentences} sentences` : '';
    return `The text says ${words}${often}${place}.`;
}
