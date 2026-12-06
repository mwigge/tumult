import { describe, expect, it } from 'vitest';

import { rowKeys } from './rows';

// Two log lines that tumultd writes 20 ns apart at shutdown. As JSON
// numbers above 2^53, JavaScript reads both as the same number.
const [SHUTDOWN_A, SHUTDOWN_B] = JSON.parse('[1796581218799569251, 1796581218799569231]');

describe('the keys of the rows of a list', () => {
    it('are all different when two rows have the same time and body', () => {
        expect(SHUTDOWN_A).toBe(SHUTDOWN_B);
        const rows = [
            { ts_ns: SHUTDOWN_A, body: 'shutdown signal received' },
            { ts_ns: SHUTDOWN_B, body: 'shutdown signal received' },
        ];

        const keys = rowKeys(rows, (row) => `${row.ts_ns} ${row.body}`);

        expect(keys).toHaveLength(2);
        expect(new Set(keys).size).toBe(2);
    });

    it('are all different for many rows of one base', () => {
        const keys = rowKeys(['a', 'a', 'a', 'b', 'a'], (row) => row);

        expect(new Set(keys).size).toBe(5);
    });

    it('do not meet when a base looks like the key of a repeated row', () => {
        const once = rowKeys(['x', 'x'], (row) => row);
        const keys = rowKeys(['x', 'x', ...once], (row) => row);

        expect(new Set(keys).size).toBe(4);
    });

    it('stay the same for a row when rows of another base come before it', () => {
        const before = rowKeys(['a', 'b'], (row) => row);
        const after = rowKeys(['c', 'a', 'b'], (row) => row);

        expect(after.slice(1)).toEqual(before);
    });

    it('are none for no rows', () => {
        expect(rowKeys([], String)).toEqual([]);
    });
});
