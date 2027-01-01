// Where a check looks from, in the words of the page. Files, the API and MCP
// use the name of the box.
import type { Layer } from './types.js';

const WORDS: Record<Layer, string> = {
    black: 'Outside',
    grey: 'Told',
    white: 'Inside',
    none: 'Nothing',
};

/** The cell of a probe: its layer as a word, or the rule when the layer
    changes with its arguments. A plugin that says neither is "not said". */
export function looksFrom(probe: { layer?: Layer; layer_note?: string }): string {
    return probe.layer_note ?? (probe.layer ? WORDS[probe.layer] : '? Not said');
}
