// The address of a link a person stored, such as the evidence of a manual
// record. A page opens it only when it is an absolute http or https
// address. Any other address is no link, and the page shows it as text:
// a `javascript:` or `data:` address would run in this site on a click.
// The browser reads the address as `URL` does, so a space or a control
// character in front of a scheme changes nothing. The API refuses such
// addresses for new links; this guard covers the links stored before.

const SCHEMES = new Set(['http:', 'https:']);

/** The address to open for `raw`, or null when it is not an http or https address. */
export function webLink(raw: string | null | undefined): string | null {
    if (!raw || !URL.canParse(raw)) return null;
    const url = new URL(raw);
    return SCHEMES.has(url.protocol) ? url.href : null;
}
