// Possibly the same: nodes of the Star Map that may be one thing under two
// names. The API lists the pairs; the drawer of a node shows the other node
// of each pair it is in, with the reasons in words. A pair is a suggestion
// for a person to review, never evidence, and nothing is merged.

import type { StarMap, StarSameReason, StarSameSignal } from '../types.js';

/** One line of the drawer: the other node of a pair and why. */
export interface SameLine {
    /** Id of the other node. */
    other: string;
    /** The reasons, in words. */
    reasons: string[];
}

const REASON_TEXT: Record<StarSameSignal, (r: StarSameReason) => string> = {
    k8s_deployment: (r) => {
        const more = r.shared !== null && r.shared > 1 ? ` and ${r.shared - 1} more` : '';
        return `both report the Kubernetes deployment ${r.value ?? ''}${more}`;
    },
    name: (r) =>
        'their names match once case, separators and one suffix such as -svc are left out ' +
        `(${r.value ?? ''})`,
    peer_name: (r) => `a service and an external peer have the same name (${r.value ?? ''})`,
    call_neighbours: (r) => `they share ${r.shared ?? 0} of ${r.of ?? 0} call neighbours`,
};

/** One reason of a pair, in plain words. */
export function sameReasonText(r: StarSameReason): string {
    return REASON_TEXT[r.signal](r);
}

/** The pairs node `id` is in: the other node of each, and the reasons in words. */
export function sameAs(map: Pick<StarMap, 'possibly_same'> | null, id: string): SameLine[] {
    if (!map) return [];
    return map.possibly_same.pairs
        .filter((p) => p.a === id || p.b === id)
        .map((p) => ({ other: p.a === id ? p.b : p.a, reasons: p.reasons.map(sameReasonText) }));
}
