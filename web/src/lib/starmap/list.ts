// The Star Map as lists: the same nodes the canvas draws, in an order a
// keyboard or a screen reader can walk.

import type { StarNode } from '../types.js';
import { KINDS, kindWord } from './style.js';

const RANK = new Map<string, number>(KINDS.map((kind, i) => [kind, i]));
const rank = (n: StarNode) => RANK.get(n.kind) ?? KINDS.length;

function before(a: StarNode, b: StarNode): number {
    if (rank(a) !== rank(b)) return rank(a) - rank(b);
    if (a.label !== b.label) return a.label < b.label ? -1 : 1;
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

/**
 * Nodes from the centre outwards, then by label. `filter` keeps the nodes
 * whose label, id, kind or the word shown for it contains it, whatever the case.
 */
export function listNodes(nodes: StarNode[], filter: string): StarNode[] {
    const wanted = filter.trim().toLowerCase();
    const has = (text: string) => text.toLowerCase().includes(wanted);
    return nodes.filter((n) => [n.label, n.id, n.kind, kindWord(n)].some(has)).sort(before);
}

/**
 * The environment of each node that shares its kind and name with another
 * node, by id, so the list can tell the two apart: a system `cdn` of the
 * manifests in production and one of a manual record in demo.
 */
export function twinEnvs(nodes: StarNode[]): Map<string, string> {
    const key = (n: StarNode) => `${kindWord(n)}\u0000${n.label}`;
    const seen = new Map<string, number>();
    for (const n of nodes) seen.set(key(n), (seen.get(key(n)) ?? 0) + 1);
    return new Map(
        nodes
            .filter((n) => (seen.get(key(n)) ?? 0) > 1)
            .map((n) => [n.id, n.env ?? 'no environment']),
    );
}
