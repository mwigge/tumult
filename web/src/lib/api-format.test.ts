import { describe, expect, it } from 'vitest';

import { ApiError, fmtTs } from './api';

// What a page prints of a refused call, and how it writes a time.

describe('ApiError', () => {
    it('prints as its reason alone, without the name of the class', () => {
        const error = new ApiError('experiment not found', 404);
        expect(String(error)).toBe('experiment not found');
        expect(`${error}`).toBe('experiment not found');
        expect(error.status).toBe(404);
    });
});

describe('fmtTs', () => {
    // Noon on 4 Dec 2026 and on 19 Dec 2025, in UTC: the same day in every time zone.
    const NOW_MS = Date.UTC(2026, 11, 4, 12, 0, 0);
    const LAST_YEAR_NS = Date.UTC(2025, 11, 19, 12, 0, 0) * 1e6;
    const THIS_YEAR_NS = Date.UTC(2026, 10, 30, 12, 0, 0) * 1e6;

    it('shows the year of a time in another year, so it does not read as a date to come', () => {
        expect(fmtTs(LAST_YEAR_NS, NOW_MS)).toContain('2025');
    });

    it('leaves the year out of a time in the current year', () => {
        expect(fmtTs(THIS_YEAR_NS, NOW_MS)).not.toContain('2026');
    });

    it('reads the current year from the clock when no time is given', () => {
        const year = new Date().getFullYear();
        expect(fmtTs(Date.UTC(year - 1, 5, 15, 12) * 1e6)).toContain(String(year - 1));
    });
});
