// The page a user goes back to after sign in. The sign-in link carries it
// in `next`, and the sign-in page takes only a path of this site from it:
// one slash first and not two, no scheme, no backslash, no control
// character, and not the sign-in page itself. Anything else is the
// overview.

const HOME = '/';
const SIGN_IN = '/login';

/** A base to read a path against; only the path of the result is used. */
const BASE = 'http://kronika.invalid';

/** Whether `raw` holds a backslash, or a control character a browser drops from a link. */
const unsafe = (raw: string) =>
    [...raw].some((ch) => ch === '\\' || ch.charCodeAt(0) < 0x20 || ch.charCodeAt(0) === 0x7f);

/** The page to go to after sign in: `raw` when it is a path of this site, else the overview. */
export function returnPath(raw: string | null | undefined): string {
    if (!raw || !raw.startsWith('/') || raw.startsWith('//')) return HOME;
    if (unsafe(raw)) return HOME;
    const path = new URL(raw, BASE).pathname.replace(/\/+$/, '');
    if (path === SIGN_IN) return HOME;
    return raw;
}

/** The sign-in link from the page at `pathname` and `search`, which it returns to. */
export function signInHref(here: { pathname: string; search: string }): string {
    const next = returnPath(`${here.pathname}${here.search}`);
    if (next === HOME) return SIGN_IN;
    return `${SIGN_IN}?${new URLSearchParams({ next })}`;
}
