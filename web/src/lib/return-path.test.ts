import { describe, expect, it } from 'vitest';

import { returnPath, signInHref } from './return-path';

// The sign-in page sends the user back to the page they came from. It
// takes only a path of this site, so a link cannot send a signed-in user
// to another site or back to the sign-in page.

describe('the page to go to after sign in', () => {
    it('is the page and the query the user came from', () => {
        expect(returnPath('/dr?target=ledger&environment=prod')).toBe(
            '/dr?target=ledger&environment=prod',
        );
    });

    it('is a plain path of this site as it is', () => {
        expect(returnPath('/runs/run-1')).toBe('/runs/run-1');
    });

    it('is the overview when the sign-in link has no page', () => {
        expect(returnPath(null)).toBe('/');
        expect(returnPath(undefined)).toBe('/');
        expect(returnPath('')).toBe('/');
    });

    it.each([
        ['a path with no slash first', 'dr?target=ledger'],
        ['a link with a scheme', 'https://example.com/dr'],
        ['a link with a scheme in capitals', 'HTTPS://example.com/dr'],
        ['a script link', 'javascript:alert(1)'],
        ['a data link', 'data:text/html,hello'],
        ['a link that starts with two slashes', '//example.com/dr'],
        ['a link that starts with three slashes', '///example.com/dr'],
        ['a link with a backslash after the slash', '/\\example.com/dr'],
        ['a link that starts with a backslash', '\\\\example.com/dr'],
        ['a path with a backslash later on', '/dr\\..\\runs'],
        ['a link with a tab between the slashes', '/\t/example.com/dr'],
        ['a link with a new line between the slashes', '/\n/example.com/dr'],
        ['a link with a space first', ' /dr'],
        ['the sign-in page', '/login'],
        ['the sign-in page with a query', '/login?next=%2Fdr'],
        ['the sign-in page with a slash last', '/login/'],
        ['the sign-in page through a dot segment', '/runs/../login'],
    ])('is the overview for %s', (_form, raw) => {
        expect(returnPath(raw)).toBe('/');
    });
});

describe('the link to the sign-in page', () => {
    it('carries the page and the query the user was on', () => {
        const href = signInHref({ pathname: '/dr', search: '?target=ledger&environment=prod' });
        expect(href).toBe('/login?next=%2Fdr%3Ftarget%3Dledger%26environment%3Dprod');
    });

    it('is the plain sign-in page from the overview', () => {
        expect(signInHref({ pathname: '/', search: '' })).toBe('/login');
    });

    it('reads back on the sign-in page as the same page and query', () => {
        const here = { pathname: '/logs', search: '?q=connection%20refused&range=24h' };
        const next = new URL(signInHref(here), 'http://kronika.test').searchParams.get('next');
        expect(returnPath(next)).toBe('/logs?q=connection%20refused&range=24h');
    });
});
