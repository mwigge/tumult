import { describe, expect, it } from 'vitest';

import { chartTokens } from '#lib/echarts.js';
import { shareLegend, sliceColors } from './shares';

const THEMES = [chartTokens('tumult-dark'), chartTokens('tumult-light')];

describe('the slices of a ring', () => {
    it('have eight colours of their own, without the second blue of a series', () => {
        for (const tokens of THEMES) {
            const colors = sliceColors(tokens);
            expect(new Set(colors).size).toBe(8);
            expect(colors).toContain(tokens.accent);
            expect(colors).not.toContain(tokens.series[4]);
        }
    });

    it('are told apart by their share, in the order of the ring', () => {
        const [tokens] = THEMES;
        if (!tokens) throw new Error('no theme');
        const legend = shareLegend(
            [
                { name: 'injection / ssh', value: 299 },
                { name: 'injection / net', value: 100 },
                { name: 'injection / stress', value: 1 },
            ],
            tokens,
        );
        expect(legend.map(({ label }) => label)).toEqual([
            'injection / ssh: 299 (75 %)',
            'injection / net: 100 (25 %)',
            'injection / stress: 1 (under 1 %)',
        ]);
        expect(legend.map(({ color }) => color)).toEqual(sliceColors(tokens).slice(0, 3));
    });
});
