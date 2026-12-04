import { describe, expect, it } from 'vitest';

import { fmtDelta } from './api';

// The change of a card of the home page against the window before it, in
// the unit of the card.

describe('fmtDelta', () => {
    it('GIVEN a change in seconds WHEN shown THEN it keeps a tenth and its unit', () => {
        expect(fmtDelta(0.183, 'seconds')).toEqual({ text: '+0.2s', cls: 'up' });
        expect(fmtDelta(-1.5, 'seconds')).toEqual({ text: '-1.5s', cls: 'down' });
        expect(fmtDelta(0.04, 'seconds')).toEqual({ text: '+0.0s', cls: 'flat' });
    });

    it('GIVEN a change of a rate WHEN shown THEN it is in percentage points', () => {
        expect(fmtDelta(-0.1875, 'ratio')).toEqual({ text: '-18.8pp', cls: 'down' });
        expect(fmtDelta(0.0004, 'ratio')).toEqual({ text: '+0.0pp', cls: 'flat' });
    });

    it('GIVEN a change of a count WHEN shown THEN it is a whole number', () => {
        expect(fmtDelta(16, 'count')).toEqual({ text: '+16', cls: 'up' });
        expect(fmtDelta(0, 'count')).toEqual({ text: '+0', cls: 'flat' });
    });

    it('GIVEN no window before WHEN shown THEN there is no change to show', () => {
        expect(fmtDelta(null, 'seconds')).toEqual({ text: '', cls: 'flat' });
    });
});
