import { describe, expect, it } from 'vitest';

import { webLink } from './web-link';

// A link a person stored, such as the evidence of a manual record, opens
// only when its address is an absolute http or https address. Any other
// address shows as text, so a click can never run a script in this site.

describe('the address a stored link opens', () => {
    it.each([
        ['an https address', 'https://wiki.example/failover', 'https://wiki.example/failover'],
        ['an http address', 'http://wiki.example/failover', 'http://wiki.example/failover'],
        ['a scheme in capitals', 'HTTPS://wiki.example/x', 'https://wiki.example/x'],
        ['a host with no path', 'https://wiki.example', 'https://wiki.example/'],
    ])('is %s', (_name, raw, href) => {
        expect(webLink(raw)).toBe(href);
    });

    it('is none when there is no address', () => {
        expect(webLink(null)).toBeNull();
        expect(webLink(undefined)).toBeNull();
        expect(webLink('')).toBeNull();
    });

    it.each([
        ['a script', 'javascript:alert(document.domain)'],
        ['a script in mixed case', 'JavaScript:alert(1)'],
        ['a script after a space', ' javascript:alert(1)'],
        ['a script after a control character', '\u0001javascript:alert(1)'],
        ['a script with a tab in its scheme', 'java\tscript:alert(1)'],
        ['a data address', 'data:text/html,<script>alert(1)</script>'],
        ['a vbscript address', 'vbscript:msgbox(1)'],
        ['a file', 'file:///etc/passwd'],
        ['a ticket key', 'OPS-7'],
        ['a path of this site', '/api/users'],
        ['an address with no scheme', '//wiki.example/x'],
    ])('is none for %s', (_name, raw) => {
        expect(webLink(raw)).toBeNull();
    });
});
