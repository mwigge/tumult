import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { ManualSignOffRow } from '../types';
import ManualSignOff from './ManualSignOff.svelte';

const approval: ManualSignOffRow = {
    id: 'so-1',
    role: 'reviewer',
    signed_by: 'bob',
    signed_at_ns: Date.UTC(2026, 10, 21) * 1e6,
    decision: 'approved',
    note: 'steps match the log',
    signed_hash: 'abc',
};

const shown = (props: Record<string, unknown>) =>
    render(ManualSignOff, {
        props: {
            experimentId: 'rec-1',
            status: 'submitted',
            signoffs: [approval],
            actor: 'carol',
            canReview: true,
            ...props,
        },
    }).body;

describe('the sign-off of a record', () => {
    it('says the record waits for one approval, and takes it with a note', () => {
        const html = shown({});
        expect(html).toContain('Waits for one approval.');
        expect(html).toContain('Sign-off note');
        expect(html).toContain('>Approve<');
        expect(html).toContain('>Reject<');
    });

    it('lists each sign-off with who gave it and the note', () => {
        const html = shown({});
        expect(html).toContain('approved');
        expect(html).toContain('bob');
        expect(html).toContain('steps match the log');
    });

    it('takes no sign-off once the record is verified', () => {
        const html = shown({ status: 'verified', signoffs: [approval] });
        expect(html).toContain('Verified with 1 approval.');
        expect(html).not.toContain('>Approve<');
    });

    it('takes no sign-off from a role that cannot give one', () => {
        const html = shown({ canReview: false });
        expect(html).not.toContain('>Approve<');
        expect(html).toContain('An approver signs off a record.');
    });

    it('takes no sign-off before the record is submitted', () => {
        const html = shown({ status: 'draft', signoffs: [] });
        expect(html).not.toContain('>Approve<');
        expect(html).toContain('A record is signed off once it is submitted.');
    });
});
