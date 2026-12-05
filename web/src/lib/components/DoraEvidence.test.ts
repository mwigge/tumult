import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { DoraExpectation } from '../types';
import DoraEvidence from './DoraEvidence.svelte';

const row = (over: Partial<DoraExpectation> = {}): DoraExpectation => ({
    id: 'dora.art8.5',
    article: '8',
    cite: 'Art. 8(5)',
    title: 'Processes dependent on ICT third-party service providers identified and documented',
    weight: 2,
    expected: 'existing',
    actual: 'unknown',
    actual_text: 'unknown',
    gap: 0,
    standing: 'unknown',
    criticality: 4,
    priority: 0,
    short: [],
    oldest_evidence_ns: null,
    oldest_evidence_date: null,
    days_until_operating: null,
    evidence: null,
    reason: 'no record citing dora.art8.5 on file',
    scope_basis: 'house',
    window_days: 365,
    ...over,
});

const NOTE = 'The external peers on the Star Map can help. A peer is not counted as evidence.';

const drawer = (over: Partial<DoraExpectation>) =>
    render(DoraEvidence, { props: { row: row(over), lei: '', onclose: () => {} } }).body;

describe('the evidence drawer of a row', () => {
    it('shows the note of the row under its title', () => {
        const body = drawer({ help: NOTE });
        expect(body).toMatch(/data-testid="row-help"[^>]*>The external peers on the Star Map/);
        expect(body.indexOf(NOTE)).toBeGreaterThan(body.indexOf('dora.art8.5'));
    });

    it('shows no note when the row has none', () => {
        expect(drawer({ help: null })).not.toContain('row-help');
        expect(drawer({})).not.toContain('row-help');
    });
});
