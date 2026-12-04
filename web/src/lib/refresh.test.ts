import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { clockTime, everyWhileVisible, REFRESH_MS } from './refresh';

/** A page that a test can hide and show, as a browser tab does. */
class Tab extends EventTarget {
    hidden = false;

    hide() {
        this.hidden = true;
        this.dispatchEvent(new Event('visibilitychange'));
    }

    show() {
        this.hidden = false;
        this.dispatchEvent(new Event('visibilitychange'));
    }
}

const SECOND = 1000;

describe('everyWhileVisible', () => {
    let tab: Tab;
    let ticks: number;
    const tick = () => {
        ticks += 1;
    };

    beforeEach(() => {
        vi.useFakeTimers();
        tab = new Tab();
        ticks = 0;
    });

    afterEach(() => {
        vi.useRealTimers();
    });

    it('reloads every 30 seconds while the page is visible', () => {
        everyWhileVisible(tick, REFRESH_MS, tab);
        vi.advanceTimersByTime(29 * SECOND);
        expect(ticks).toBe(0);
        vi.advanceTimersByTime(SECOND);
        expect(ticks).toBe(1);
        vi.advanceTimersByTime(60 * SECOND);
        expect(ticks).toBe(3);
    });

    it('does not reload while the page is hidden', () => {
        everyWhileVisible(tick, REFRESH_MS, tab);
        vi.advanceTimersByTime(10 * SECOND);
        tab.hide();
        vi.advanceTimersByTime(120 * SECOND);
        expect(ticks).toBe(0);
    });

    it('reloads at once on return when a period went by while hidden', () => {
        everyWhileVisible(tick, REFRESH_MS, tab);
        vi.advanceTimersByTime(10 * SECOND);
        tab.hide();
        vi.advanceTimersByTime(35 * SECOND);
        tab.show();
        vi.advanceTimersByTime(1);
        expect(ticks).toBe(1);
        vi.advanceTimersByTime(REFRESH_MS);
        expect(ticks).toBe(2);
    });

    it('waits out the rest of the period on a quick return', () => {
        everyWhileVisible(tick, REFRESH_MS, tab);
        vi.advanceTimersByTime(10 * SECOND);
        tab.hide();
        vi.advanceTimersByTime(10 * SECOND);
        tab.show();
        vi.advanceTimersByTime(9 * SECOND);
        expect(ticks).toBe(0);
        vi.advanceTimersByTime(SECOND);
        expect(ticks).toBe(1);
    });

    it('starts on a hidden page only once it is shown', () => {
        tab.hidden = true;
        everyWhileVisible(tick, REFRESH_MS, tab);
        vi.advanceTimersByTime(90 * SECOND);
        expect(ticks).toBe(0);
        tab.show();
        vi.advanceTimersByTime(1);
        expect(ticks).toBe(1);
    });

    it('counts the period from a restart, such as a reload by hand', () => {
        const timer = everyWhileVisible(tick, REFRESH_MS, tab);
        vi.advanceTimersByTime(20 * SECOND);
        timer.restart();
        vi.advanceTimersByTime(29 * SECOND);
        expect(ticks).toBe(0);
        vi.advanceTimersByTime(SECOND);
        expect(ticks).toBe(1);
    });

    it('keeps the period when a reload fails', () => {
        let calls = 0;
        const failing = () => {
            calls += 1;
            throw new Error('the daemon is gone');
        };
        everyWhileVisible(failing, REFRESH_MS, tab);
        expect(() => vi.advanceTimersByTime(REFRESH_MS)).toThrow('the daemon is gone');
        expect(() => vi.advanceTimersByTime(REFRESH_MS)).toThrow('the daemon is gone');
        expect(calls).toBe(2);
    });

    it('stops for good: no reload, and a shown page starts none', () => {
        const timer = everyWhileVisible(tick, REFRESH_MS, tab);
        timer.stop();
        tab.hide();
        tab.show();
        timer.restart();
        vi.advanceTimersByTime(120 * SECOND);
        expect(ticks).toBe(0);
    });
});

describe('clockTime', () => {
    it('is the local time of day in hours, minutes and seconds', () => {
        expect(clockTime(new Date(2026, 11, 4, 9, 5, 7))).toBe('09:05:07');
        expect(clockTime(new Date(2026, 11, 4, 23, 59, 59))).toBe('23:59:59');
        expect(clockTime(new Date(2026, 11, 4, 0, 0, 0))).toBe('00:00:00');
    });
});
