import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import { describe, expect, it } from 'vitest';

// Colour is never the only signal. Red beside green is where it goes wrong
// first, so each file whose script draws in both the ok and the fail colour
// is listed here with the word or the sign that says the same. The scan
// can not see a picture: a second chart in a listed file is for the review.

const SRC = fileURLToPath(new URL('..', import.meta.url));

const SAID_BY: Record<string, string> = {
    'lib/chart-theme.ts': 'nothing: it names the colours and draws none',
    'lib/components/Waterfall.svelte': 'a mark and a word before the time of each span',
    'lib/overlays.ts':
        'stripes in the failed part of a bar, and a line of its own kind for how a run ended',
    'routes/logs/+page.svelte': 'stripes in the bars of an error',
};

/** The script of `file`: all of a TS file, and the script blocks of a Svelte file. */
function script(file: string): string {
    const text = readFileSync(`${SRC}/${file}`, 'utf8');
    if (!file.endsWith('.svelte')) return text;
    return [...text.matchAll(/<script[^>]*>([\s\S]*?)<\/script>/g)].map((m) => m[1]).join('\n');
}

/** Whether `code` draws in the colour role `role`: a chart token, a CSS variable or a tone. */
const draws = (code: string, role: 'ok' | 'fail') =>
    new RegExp(`\\b(?:t|tokens)\\.${role}\\b|var\\(--${role}\\)|\\btone: '${role}'`).test(code);

describe('the colours of good and bad', () => {
    it('are drawn together only where a word or a sign says the same', () => {
        const both = readdirSync(SRC, { recursive: true, encoding: 'utf8' })
            .filter((file) => /\.(ts|svelte)$/.test(file) && !file.endsWith('.test.ts'))
            .filter((file) => draws(script(file), 'ok') && draws(script(file), 'fail'))
            .sort();

        expect(both).toEqual(Object.keys(SAID_BY).sort());
    });
});
