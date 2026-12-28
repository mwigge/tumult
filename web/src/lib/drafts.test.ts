import { expect, it } from 'vitest';
import { draftedBy, isCandidate, newRunHref, startText, testHref } from './drafts.js';
import type { DryRunResponse } from './types.js';

it('says that an agent drafted for a user, or the user alone', () => {
    expect(draftedBy({ drafted_by: 'olga', client: 'claude-code' })).toBe(
        'Drafted by an agent for olga',
    );
    expect(draftedBy({ drafted_by: 'olga', client: null })).toBe('Drafted by olga');
});

it('opens New run in the environment and on the target of the draft', () => {
    const draft = { registry_id: 'reg-1', environment: 'staging', target: 'cache & more' };
    expect(newRunHref(draft)).toBe('/runs/new?registry_id=reg-1&env=staging&target=cache+%26+more');
    expect(newRunHref({ ...draft, target: null })).toBe('/runs/new?registry_id=reg-1&env=staging');
});

it('gives a suggested test the page of a draft, and knows it by its id', () => {
    expect(testHref('cand-1')).toBe('/drafts/cand-1');
    expect([isCandidate('cand-1'), isCandidate('draft-1')]).toEqual([true, false]);
});

it('says what the button does: it asks for the run, or starts the test at once', () => {
    const dry = (needs_approval: boolean) => ({ valid: true, needs_approval }) as DryRunResponse;
    const asks =
        'The button asks for the run. Nothing happens to cache before the run is approved.';
    expect(startText(dry(true), 'cache')).toBe(asks);
    expect(startText(dry(false), 'cache')).toBe('The test starts at once.');
    expect(startText(null, null)).toContain('Nothing happens to the service before');
});
