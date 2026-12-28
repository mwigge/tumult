import { expect, test } from 'vitest';

import { foundText, proposedNote } from './causes';
import type { CauseProposal } from './types';

const proposal = (over: Partial<CauseProposal> = {}): CauseProposal => ({
    symptom: 'disk',
    says: 'its disk is full or slow',
    words: ['disk full'],
    sentence: 'We had a disk full of logs.',
    under_a_cause: false,
    sentences: 1,
    ...over,
});

test('a proposal says which words led to it, how often and where', () => {
    expect(proposedNote(proposal())).toBe('The text says "disk full".');
    const more = { words: ['disk full', 'iowait'], sentences: 3, under_a_cause: true };
    expect(proposedNote(proposal(more))).toBe(
        'The text says "disk full", "iowait" in 3 sentences, in the part on the cause.',
    );
});

test('the read says what is left to do', () => {
    const read = { text_sha256: '', proposals: [proposal()] };
    expect(foundText({ ...read, proposals: [] }, 0)).toContain('found no words it knows');
    expect(foundText(read, 1)).toBe('Did this happen? Confirm only what is true.');
    expect(foundText(read, 0)).toBe('You answered every proposal of the text.');
});
