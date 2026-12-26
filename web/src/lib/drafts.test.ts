import { expect, it } from 'vitest';
import { draftedBy, newRunHref } from './drafts.js';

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
