// Where a check looks from, in the words of the page. Files, the API and MCP
// use the name of the box.
import type { Layer } from './types.js';

/** How a step says where it looks from, when Tumult can not know. */
export const LAYER_GUIDE_URL =
    'https://tumult.rs/guides/experiment-format.html#where-a-probe-looks-from';

const WORDS: Record<Layer, string> = {
    black: 'Outside',
    grey: 'Told',
    white: 'Inside',
    none: 'Nothing',
};

/** The plain word of a layer. */
export const layerWord = (layer: Layer): string => WORDS[layer];

/** The cell of a probe: its layer as a word, or the rule when the layer
    changes with its arguments. A plugin that says neither is "not said". */
export function looksFrom(probe: { layer?: Layer; layer_note?: string }): string {
    return probe.layer_note ?? (probe.layer ? WORDS[probe.layer] : '? Not said');
}
