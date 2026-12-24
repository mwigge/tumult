// A call the API refuses with 401 means the session is gone: the client
// sends the user to the sign-in page, with the page they were on. `fetch`
// and the router are the edges of the client, so they stand in here; the
// Playwright spec tests/sign-in.spec.ts drives the same flow in a browser.
import { afterEach, describe, expect, it, vi } from 'vitest';

const { goto } = vi.hoisted(() => ({ goto: vi.fn() }));
vi.mock('$app/navigation', () => ({ goto }));

import { api, ApiError } from './api';

/** Answer every call with `status`, while the browser is at `pathname` and `search`. */
function refuse(status: number, body: unknown, pathname: string, search = '') {
    vi.stubGlobal('window', { location: { pathname, search } });
    vi.stubGlobal(
        'fetch',
        async () =>
            new Response(JSON.stringify(body), {
                status,
                headers: { 'content-type': 'application/json' },
            }),
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
    goto.mockReset();
});

describe('a call without a session', () => {
    it('sends the user to sign in, with the page and the query they were on', async () => {
        refuse(401, { error: 'authentication required' }, '/dr', '?target=ledger&environment=prod');
        await expect(api.dr({ target: 'ledger' })).rejects.toBeInstanceOf(ApiError);
        expect(goto).toHaveBeenCalledWith(
            '/login?next=%2Fdr%3Ftarget%3Dledger%26environment%3Dprod',
        );
    });

    it('sends the user to the plain sign-in page from the overview', async () => {
        refuse(401, { error: 'authentication required' }, '/');
        await expect(api.overview('24h')).rejects.toBeInstanceOf(ApiError);
        expect(goto).toHaveBeenCalledWith('/login');
    });

    it('stays on the sign-in page when the user is there already', async () => {
        refuse(401, { error: 'authentication required' }, '/login', '?next=%2Fdr');
        await expect(api.overview('24h')).rejects.toBeInstanceOf(ApiError);
        expect(goto).not.toHaveBeenCalled();
    });

    it('gives a refused sign in to the page and does not move it', async () => {
        refuse(401, { error: 'invalid credentials' }, '/login', '?next=%2Fdr');
        await expect(api.login('bob', 'wrong')).rejects.toThrow('invalid credentials');
        expect(goto).not.toHaveBeenCalled();
    });
});

describe('a call that nothing answers', () => {
    it('says in plain words that Krönika is off, and keeps the cause', async () => {
        const cause = new TypeError('Failed to fetch');
        vi.stubGlobal('fetch', () => Promise.reject(cause));
        const refused = await api.overview('24h').catch((e: unknown) => e);
        expect(refused).not.toBeInstanceOf(ApiError);
        expect(String(refused)).toBe(
            'Krönika does not answer. Check that it runs and that you are online, then load the page again.',
        );
        expect((refused as Error).cause).toBe(cause);
    });
});
