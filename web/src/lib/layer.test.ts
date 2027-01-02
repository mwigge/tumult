import { describe, expect, it } from 'vitest';
import { layerLetters, layerWords, looksFrom } from './layer.js';
import type { LayerPlace, PlaceState } from './types.js';

const places = (states: readonly PlaceState[]): LayerPlace[] =>
    (['black', 'grey', 'white'] as const).map((layer, i) => ({
        layer,
        state: states[i],
        checked_ns: null,
        recorded_ns: null,
    }));

describe('how a service was seen, in short', () => {
    it.each([
        [
            'OTI',
            ['checked', 'recorded', 'recorded'],
            'Outside checked · Told recorded · Inside recorded',
        ],
        ['T', ['none', 'recorded', 'none'], 'Outside none · Told recorded · Inside none'],
        ['O×T', ['gap', 'checked', 'none'], 'Outside gap · Told checked · Inside none'],
        [
            'O?T?I',
            ['not_said', 'not_recorded', 'checked'],
            'Outside not said · Told not recorded · Inside checked',
        ],
        ['O▲', ['stale', 'none', 'none'], 'Outside stale · Told none · Inside none'],
        ['–', ['none', 'none', 'none'], 'Outside none · Told none · Inside none'],
    ] as const)('writes %s for %j', (letters, states, words) => {
        expect(layerLetters(places(states))).toBe(letters);
        expect(layerWords(places(states))).toBe(words);
    });
});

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
