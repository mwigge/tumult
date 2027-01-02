// Where a check looks from, in the words of the page. Files, the API and MCP
// use the name of the box.
import { BAND, UNSCORED } from './chart-theme';
import type { StateLook } from './state-look';
import type { Layer, LayerPlace, PlaceState } from './types.js';

/** How a step says where it looks from, when Tumult can not know. */
export const LAYER_GUIDE_URL =
    'https://tumult.rs/guides/experiment-format.html#where-a-probe-looks-from';

/** The page that explains the three places, and which check is which. */
export const LAYER_CONCEPT_URL = 'https://tumult.rs/concepts/where-the-test-looked-from.html';

const WORDS: Record<Layer, string> = {
    black: 'Outside',
    grey: 'Told',
    white: 'Inside',
    none: 'Nothing',
};

/** How each state of a place looks, on the page of a run and in the coverage
    by layer: its word and its sign say it without the colour. */
export const PLACE_STATES: Readonly<Record<PlaceState, StateLook>> = {
    checked: { word: 'checked', sign: '✓', color: BAND.good, filled: true },
    recorded: { word: 'recorded', sign: '●', color: BAND.good, filled: false },
    gap: { word: 'gap', sign: '×', color: BAND.poor, filled: false },
    stale: { word: 'stale', sign: '▲', color: BAND.fair, filled: true },
    none: { word: 'none', sign: '–', color: UNSCORED, filled: false },
    not_said: { word: 'not said', sign: '?', color: UNSCORED, filled: false },
    not_recorded: { word: 'not recorded', sign: '?', color: UNSCORED, filled: false },
};

/** The plain word of a layer. */
export const layerWord = (layer: Layer): string => WORDS[layer];

/** The first letter of each place a service was seen from, for a name on the
    map: with the sign of its state when nothing of these days is there and it
    is not plain "none". `–` when every place is "none". */
export function layerLetters(places: LayerPlace[]): string {
    const letters = places.map(({ layer, state }) => {
        if (state === 'none') return '';
        const seen = state === 'checked' || state === 'recorded';
        return layerWord(layer)[0] + (seen ? '' : PLACE_STATES[state].sign);
    });
    return letters.join('') || PLACE_STATES.none.sign;
}

/** The same in words, each place with its state. */
export const layerWords = (places: LayerPlace[]): string =>
    places.map(({ layer, state }) => `${layerWord(layer)} ${PLACE_STATES[state].word}`).join(' · ');

/** The cell of a probe: its layer as a word, or the rule when the layer
    changes with its arguments. A plugin that says neither is "not said". */
export function looksFrom(probe: { layer?: Layer; layer_note?: string }): string {
    return probe.layer_note ?? (probe.layer ? WORDS[probe.layer] : '? Not said');
}
