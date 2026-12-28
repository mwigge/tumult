import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
    endText,
    lasted,
    noPostMortem,
    notReadText,
    servicesOf,
    statusLabel,
} from './tool-incidents';
import type { ToolIncident } from './types';

const incident = (over: Partial<ToolIncident> = {}): ToolIncident => ({
    lei: 'tool:pager',
    connector: 'pager',
    tool: 'PagerDuty',
    reference: 'P1',
    environment: 'staging',
    status: 'over',
    is_read: true,
    last_read_at: '2026-12-01T12:00:00Z',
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
        const back = noPostMortem(incident({ status: 'withdrawn', is_read: false }));
        expect(back).toContain('no longer shows it to Tumult, so Tumult keeps no text of it');
        const gone = noPostMortem(incident({ is_read: false }));
        expect(gone).toContain('The connector pager does not read the incidents of staging');
        expect(gone).not.toContain('again each hour');
    });

    describe('that no connector reads any more', () => {
        beforeEach(() => void vi.useFakeTimers({ now: Date.parse('2026-12-01T15:00:00Z') }));
        afterEach(() => void vi.useRealTimers());

        it('is not called open, and nobody says that it ended', () => {
            const unknown = incident({ status: 'unknown', is_read: false, ended_at: null });
            expect(statusLabel('unknown')).toBe('unknown');
            expect(lasted(unknown)).toBe('open when last read, 3h ago');
            expect(endText(unknown)).toBe('open when last read, 3h ago');
            expect(notReadText(unknown)).toBe(
                'It was open when Tumult last read it, 2026-12-01 12:00 UTC. The connector pager does not read the incidents of staging any more, so Tumult can not tell if it ended.',
            );
            const never = incident({ ...unknown, last_read_at: null });
            expect(lasted(never)).toBe('open when last read');
            expect(notReadText(never)).toContain('when Tumult last read it. The connector');
        });

        it('has no such line when it is open and read, or when it is over', () => {
            expect(notReadText(incident({ status: 'open' }))).toBeNull();
            expect(notReadText(incident({ is_read: false }))).toBeNull();
        });
    });
});
