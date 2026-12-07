// The DORA exports a person saves from the DORA view: where the daemon
// serves each file. A plain link sends the session, and the daemon names
// the file it sends.

export interface DoraExportLink {
    /** What the link says. */
    label: string;
    /** Where the daemon serves the file. */
    href: string;
}

const EXPORT = '/api/dora/export';

/** The exports for the legal entity `lei`: its OSCAL results, then the
    catalogue of the registry as Tumult JSON, as an OSCAL catalog and as
    each profile of it. With no LEI the results are of the first legal
    entity registered. */
export function doraExportLinks(lei: string): DoraExportLink[] {
    const entity = lei ? `?lei=${encodeURIComponent(lei)}` : '';
    return [
        { label: 'OSCAL results', href: `${EXPORT}/results${entity}` },
        { label: 'Catalogue (JSON)', href: `${EXPORT}/catalog` },
        { label: 'OSCAL catalog', href: `${EXPORT}/oscal` },
        { label: 'OSCAL profile core', href: `${EXPORT}/oscal?profile=core` },
        { label: 'OSCAL profile full', href: `${EXPORT}/oscal?profile=full` },
    ];
}
