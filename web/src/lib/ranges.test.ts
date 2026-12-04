import { describe, expect, it } from 'vitest';

import {
    bucketAxis,
    DRILL_RANGES,
    keepRange,
    RANGE_SECONDS,
    RANGES,
    rangeAxis,
    SHORT_RANGES,
} from './ranges';

const HOUR_S = 3600;
const DAY_S = 86_400;
// 2026-11-16 07:20 UTC: early in the day, so a daily bar centred on
// midnight would otherwise push the axis to noon, past now.
const NOW = Date.UTC(2026, 10, 16, 7, 20);

describe('the ranges', () => {
    it('GIVEN the table WHEN it is read THEN every range the API takes comes shortest first', () => {
        const every = Object.keys(RANGE_SECONDS);
        expect(every).toEqual(['15m', '1h', '6h', '24h', '7d', '14d', '30d']);
        expect(every.map((range) => RANGE_SECONDS[range])).toEqual([
            900,
            HOUR_S,
            6 * HOUR_S,
            DAY_S,
            7 * DAY_S,
            14 * DAY_S,
            30 * DAY_S,
        ]);
    });

    it('GIVEN a page that drills into traces or logs WHEN it lists its ranges THEN 15m, 1h and 6h come first', () => {
        expect(DRILL_RANGES).toEqual(['15m', '1h', '6h', '24h', '7d', '14d']);
    });

    it('GIVEN a page of runs or evidence WHEN it lists its ranges THEN it keeps the ranges of a day or more', () => {
        expect(SHORT_RANGES).toEqual(['24h', '7d', '14d']);
        expect(RANGES).toEqual(['24h', '7d', '14d', '30d']);
    });
});

describe('keepRange', () => {
    it('GIVEN a page with a range WHEN it links on THEN the link keeps the range', () => {
        expect(keepRange('/traces/t-1', '15m')).toBe('/traces/t-1?range=15m');
    });

    it('GIVEN a link with a query WHEN the range is kept THEN it comes last', () => {
        expect(keepRange('/traces?attr=k%3Dv', '1h')).toBe('/traces?attr=k%3Dv&range=1h');
    });

    it('GIVEN a page with no range WHEN it links on THEN the link names none', () => {
        expect(keepRange('/traces', null)).toBe('/traces');
        expect(keepRange('/traces', '')).toBe('/traces');
    });
});

describe('the axes of a short range', () => {
    // 07:20:07: seven seconds into a bucket of 15 s.
    const LATER = Date.UTC(2026, 10, 16, 7, 20, 7);

    it('GIVEN buckets of 15 s over 15 minutes WHEN the axis is built THEN it starts half a bucket before the first one', () => {
        const firstBucket = Date.UTC(2026, 10, 16, 7, 5);
        expect(bucketAxis('15m', 15, LATER)).toEqual({ min: firstBucket - 7_500, max: LATER });
    });

    it('GIVEN buckets of a minute over an hour WHEN the axis is built THEN it holds sixty bars', () => {
        const axis = bucketAxis('1h', 60, NOW);
        expect((axis.max - axis.min) / 60_000).toBe(60.5);
    });

    it('GIVEN 6 hours WHEN the axis is built THEN it covers those 6 hours up to now', () => {
        expect(rangeAxis('6h', NOW)).toEqual({ min: NOW - 6 * HOUR_S * 1000, max: NOW });
    });
});

describe('bucketAxis', () => {
    it('GIVEN daily buckets WHEN the axis is built THEN it ends at now', () => {
        expect(bucketAxis('7d', DAY_S, NOW).max).toBe(NOW);
    });

    it('GIVEN daily buckets WHEN the axis is built THEN the first bucket is shown whole', () => {
        const firstBucket = Date.UTC(2026, 10, 9);
        expect(bucketAxis('7d', DAY_S, NOW).min).toBe(firstBucket - (DAY_S * 1000) / 2);
    });

    it('GIVEN hourly buckets WHEN the axis is built THEN it starts half a bucket before the first hour', () => {
        const firstBucket = Date.UTC(2026, 10, 15, 7);
        expect(bucketAxis('24h', HOUR_S, NOW)).toEqual({
            min: firstBucket - (HOUR_S * 1000) / 2,
            max: NOW,
        });
    });

    it('GIVEN a bucket older than the range WHEN the axis is built THEN that bar is shown whole', () => {
        const old = Date.UTC(2026, 10, 14, 11);
        expect(bucketAxis('24h', HOUR_S, NOW, [old, old + HOUR_S * 1000]).min).toBe(
            old - (HOUR_S * 1000) / 2,
        );
    });

    it('GIVEN a bucket that starts after now WHEN the axis is built THEN that bar is shown whole', () => {
        const ahead = Date.UTC(2026, 10, 16, 8);
        expect(bucketAxis('24h', HOUR_S, NOW, [ahead - HOUR_S * 1000, ahead]).max).toBe(
            ahead + (HOUR_S * 1000) / 2,
        );
    });

    it('GIVEN buckets inside the range WHEN the axis is built THEN they do not move it', () => {
        const inside = [Date.UTC(2026, 10, 16, 5), Date.UTC(2026, 10, 16, 7)];
        expect(bucketAxis('24h', HOUR_S, NOW, inside)).toEqual(bucketAxis('24h', HOUR_S, NOW));
    });

    it('GIVEN an unknown range WHEN the axis is built THEN it covers the last 24 hours', () => {
        expect(bucketAxis('bogus', HOUR_S, NOW)).toEqual(bucketAxis('24h', HOUR_S, NOW));
    });
});

describe('rangeAxis', () => {
    it('GIVEN a range WHEN the axis is built THEN it covers that range and ends at now', () => {
        expect(rangeAxis('7d', NOW)).toEqual({ min: NOW - 7 * DAY_S * 1000, max: NOW });
    });

    it('GIVEN points inside the range WHEN the axis is built THEN they do not move it', () => {
        expect(rangeAxis('24h', NOW, [NOW - HOUR_S * 1000])).toEqual(rangeAxis('24h', NOW));
    });

    it('GIVEN a point older than the range WHEN the axis is built THEN it starts at that point', () => {
        const old = NOW - 3 * DAY_S * 1000;
        expect(rangeAxis('24h', NOW, [old, NOW - 1]).min).toBe(old);
    });

    it('GIVEN a point after now WHEN the axis is built THEN it ends at that point', () => {
        const ahead = NOW + HOUR_S * 1000;
        expect(rangeAxis('24h', NOW, [ahead]).max).toBe(ahead);
    });

    it('GIVEN an unknown range WHEN the axis is built THEN it covers the last 24 hours', () => {
        expect(rangeAxis('bogus', NOW)).toEqual(rangeAxis('24h', NOW));
    });
});
