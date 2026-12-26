import { describe, expect, it } from 'vitest';

import { aimOf, authorHref, launchHref } from './author.js';

const aim = { target: 'cache & more', environment: 'dev' };

describe('a test of one target', () => {
    it('keeps the target and the environment from a finding to New run', () => {
        const href = authorHref('/author', aim);
        expect(href).toBe('/author?target=cache+%26+more&env=dev');
        expect(aimOf(new URLSearchParams(href.split('?')[1]))).toEqual(aim);
        expect(launchHref('reg-1', aim)).toBe(
            '/runs/new?registry_id=reg-1&env=dev&target=cache+%26+more',
        );
    });

    it('names an action of the catalog too', () => {
        const action = { plugin: 'tumult-network', action: 'add-latency' };
        expect(authorHref('/author/new', aim, action)).toBe(
            '/author/new?plugin=tumult-network&action=add-latency&target=cache+%26+more&env=dev',
        );
    });

    it('leaves out what is not known', () => {
        const none = aimOf(new URLSearchParams());
        expect(none).toEqual({ target: '', environment: '' });
        expect(authorHref('/author', none)).toBe('/author');
        expect(launchHref('reg-1', none)).toBe('/runs/new?registry_id=reg-1');
    });
});
