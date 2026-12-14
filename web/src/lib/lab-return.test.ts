import { describe, expect, it } from 'vitest';

import { labReturn } from './lab-return';

// A learn lab opens the page of its run with its own address as `lab`, so
// the page can link back to the lab. The labs run on this machine, so only
// a loopback address is a lab: any other value shows no link, and a link
// cannot send a user to another site.

describe('the lab a run page links back to', () => {
    it.each([
        ['the tour of the labs shell', 'http://localhost:8088/tour/'],
        ['the chaos lab at the loopback address', 'http://127.0.0.1:8088/chaos/'],
        ['a lab at the IPv6 loopback address', 'http://[::1]:8088/perf/'],
        ['the chaos lab alone', 'http://localhost:8089/'],
        ['a lab behind https', 'https://localhost:8443/chaos/'],
    ])('is %s', (_name, raw) => {
        expect(labReturn(raw)).toBe(raw);
    });

    it('is none when the page has no lab', () => {
        expect(labReturn(null)).toBeNull();
        expect(labReturn(undefined)).toBeNull();
        expect(labReturn('')).toBeNull();
    });

    it.each([
        ['another site', 'https://example.com/chaos/'],
        ['a site whose name starts with localhost', 'http://localhost.example.com/'],
        ['another address of this network', 'http://192.168.1.10:8088/'],
        ['an address with a user and a password', 'http://user:secret@localhost:8088/'],
        ['a script link', 'javascript:alert(1)'],
        ['a data link', 'data:text/html,hello'],
        ['a file', 'file:///etc/passwd'],
        ['a path of this site', '/experiments'],
        ['a link that starts with two slashes', '//localhost:8088/'],
        ['text that is no address', 'the chaos lab'],
    ])('is none for %s', (_name, raw) => {
        expect(labReturn(raw)).toBeNull();
    });
});
