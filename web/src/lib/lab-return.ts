// The learn lab a run page links back to. A lab page opens the page of its
// run in Krönika with its own address as `lab`. The labs run on this
// machine, so the page takes a loopback address only, over http or https,
// with no user or password. Any other value is no lab, and the page shows
// no link back.

const LOOPBACK = new Set(['localhost', '127.0.0.1', '[::1]']);
const SCHEMES = new Set(['http:', 'https:']);

/** The address of the lab in `raw`, or null when `raw` is not a lab of this machine. */
export function labReturn(raw: string | null | undefined): string | null {
    if (!raw || !URL.canParse(raw)) return null;
    const url = new URL(raw);
    if (!SCHEMES.has(url.protocol) || !LOOPBACK.has(url.hostname)) return null;
    if (url.username || url.password) return null;
    return url.href;
}
