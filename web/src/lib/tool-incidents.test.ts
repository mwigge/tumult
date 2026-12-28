import { describe, expect, it } from 'vitest';

import { endText, lasted, noPostMortem, servicesOf, statusLabel } from './tool-incidents';
import type { ToolIncident } from './types';

const incident = (over: Partial<ToolIncident> = {}): ToolIncident => ({
    lei: 'tool:pager',
    connector: 'pager',
    tool: 'PagerDuty',
    reference: 'P1',
    environment: 'staging',
    status: 'over',
    severity: null,
    title: null,
    link: null,
    started_at: '2026-12-01T10:00:00Z',
    ended_at: '2026-12-01T10:42:00Z',
    changed_at: '2026-12-01T10:42:00Z',
    first_seen_at: '2026-12-01T10:05:00Z',
    links: [],
    test: { can_make: false, why_not: '', what_to_do: '' },
    ...over,
});

describe('an incident of a tool', () => {
    it('says how it is in plain words', () => {
        expect(statusLabel('open')).toBe('open');
        expect(statusLabel('withdrawn')).toBe('taken back');
    });

    it('says how long it lasted, or why nobody knows', () => {
        expect(lasted(incident())).toBe('42m 0s');
        expect(endText(incident())).toBe('2026-12-01 10:42 UTC');
        const open = incident({ status: 'open', ended_at: null });
        expect(lasted(open)).toBe('still open');
        const noEnd = incident({ ended_at: null });
        expect(lasted(noEnd)).toBe('the tool gives no end');
        expect(endText(noEnd)).toBe('the tool gives no end');
    });

    it('names the services it is linked to, and nothing else', () => {
        const link = (kind: 'service' | 'test', target: string) => ({
            kind,
            target,
            added_by: 'ada',
            added_at: '2026-12-01T10:05:00Z',
            import_id: null,
        });
        const links = [link('service', 'shop'), link('test', 'Stop it'), link('service', 'db')];
        expect(servicesOf(incident({ links }))).toEqual(['shop', 'db']);
    });

    it('says when its post-mortem comes', () => {
        expect(noPostMortem(incident({ status: 'open' }))).toContain('when it is over');
        expect(noPostMortem(incident())).toContain('Tumult asks PagerDuty for it again');
    });
});
