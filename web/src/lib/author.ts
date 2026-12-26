// The way from a finding to a test of its target: the links keep the target
// and the environment until New run, so nobody types them again.

/** What a test is for; an empty field is not known. */
export interface Aim {
    target: string;
    environment: string;
}

/** The aim that the query of a page names. */
export function aimOf(query: Pick<URLSearchParams, 'get'>): Aim {
    return { target: query.get('target') ?? '', environment: query.get('env') ?? '' };
}

/** The page `path` of Author for `aim`, with an action of the catalog when there is one. */
export function authorHref(
    path: string,
    aim: Aim,
    action: { plugin: string; action: string } | null = null,
): string {
    const query = new URLSearchParams(action ?? {});
    if (aim.target) query.set('target', aim.target);
    if (aim.environment) query.set('env', aim.environment);
    return query.size > 0 ? `${path}?${query}` : path;
}

/** New run with the experiment `registryId` picked, for `aim`. */
export function launchHref(registryId: string, aim: Aim): string {
    const query = new URLSearchParams({ registry_id: registryId });
    if (aim.environment) query.set('env', aim.environment);
    if (aim.target) query.set('target', aim.target);
    return `/runs/new?${query}`;
}
