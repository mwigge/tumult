// The download links of the DORA exports: where each file is, for the
// legal entity on show.
import { describe, expect, it } from 'vitest';

import { doraExportLinks } from './dora-exports';

describe('the download links of the DORA exports', () => {
    it('give the results of the legal entity on show and each file of the registry', () => {
        expect(doraExportLinks('529900T8BM49AURSDO55')).toEqual([
            {
                label: 'OSCAL results',
                href: '/api/dora/export/results?lei=529900T8BM49AURSDO55',
            },
            { label: 'Catalogue (JSON)', href: '/api/dora/export/catalog' },
            { label: 'OSCAL catalog', href: '/api/dora/export/oscal' },
            { label: 'OSCAL profile core', href: '/api/dora/export/oscal?profile=core' },
            { label: 'OSCAL profile full', href: '/api/dora/export/oscal?profile=full' },
        ]);
    });

    it('give the results of the first legal entity when none is chosen', () => {
        expect(doraExportLinks('')[0].href).toBe('/api/dora/export/results');
    });

    it('keep a legal entity id inside its query value', () => {
        expect(doraExportLinks('A&profile=x')[0].href).toBe(
            '/api/dora/export/results?lei=A%26profile%3Dx',
        );
    });
});
