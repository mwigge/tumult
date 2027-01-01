import { describe, expect, it } from 'vitest';
import { looksFrom } from './layer.js';

describe('looksFrom', () => {
    it('says the plain word of each layer', () => {
        const words = (['black', 'grey', 'white', 'none'] as const).map((layer) =>
            looksFrom({ layer }),
        );
        expect(words).toEqual(['Outside', 'Told', 'Inside', 'Nothing']);
    });

    it('says the rule when the layer changes with the arguments', () => {
        expect(looksFrom({ layer_note: 'Outside, or Told for /health' })).toBe(
            'Outside, or Told for /health',
        );
    });

    it('does not guess when the plugin does not say it', () => {
        expect(looksFrom({})).toBe('? Not said');
    });
});
