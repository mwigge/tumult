import { describe, expect, it } from 'vitest';
import { RISE, SPACING, spread } from './force.js';
import { keepPlaces } from './keep.js';
import { layoutStar } from './layout.js';
import type { LayoutEdge, LayoutNode, Point } from './layout.js';

const map = (entries: [string, Point][]) => new Map<string, Point>(entries);

/** Keep the places of `before` for the nodes of the fresh layout `fresh`. */
const keep = (before: Map<string, Point>, fresh: Map<string, Point>) =>
    keepPlaces(before, [...fresh.keys()], () => fresh);

const at = (placed: Map<string, Point>, id: string): Point => {
    const point = placed.get(id);
    if (!point) throw new Error(`${id} is not placed`);
    return point;
};

/** 1 is the room a node and its caption need: `SPACING` wide, `RISE` high. */
const clearance = (a: Point, b: Point) => Math.hypot((a[0] - b[0]) / SPACING, (a[1] - b[1]) / RISE);

function closest(placed: Map<string, Point>): number {
    const points = [...placed.values()];
    let least = Infinity;
    for (let i = 0; i < points.length; i += 1) {
        for (let j = i + 1; j < points.length; j += 1) {
            least = Math.min(least, clearance(points[i], points[j]));
        }
    }
    return least;
}

describe('keepPlaces', () => {
    it('keeps every node that was on the map where it was', () => {
        const before = map([
            ['org:', [0, 0]],
            ['sys:demo/api', [240, 0]],
        ]);
        const fresh = map([
            ['org:', [-80, 30]],
            ['sys:demo/api', [400, 120]],
        ]);
        expect(keep(before, fresh)).toEqual(before);
    });

    it('lays nothing out when no node is new', () => {
        const before = map([
            ['org:', [0, 0]],
            ['sys:demo/api', [240, 0]],
            ['sys:demo/gone', [0, 240]],
        ]);
        let layouts = 0;
        const layout = () => {
            layouts += 1;
            return map([]);
        };
        const placed = keepPlaces(before, ['sys:demo/api', 'org:'], layout);
        expect(layouts).toBe(0);
        expect(placed).toEqual(
            map([
                ['sys:demo/api', [240, 0]],
                ['org:', [0, 0]],
            ]),
        );
    });

    it('drops a node that left the map', () => {
        const before = map([
            ['org:', [0, 0]],
            ['sys:demo/api', [240, 0]],
            ['sys:demo/gone', [0, 240]],
        ]);
        const fresh = map([
            ['org:', [0, 0]],
            ['sys:demo/api', [240, 0]],
        ]);
        const placed = keep(before, fresh);
        expect([...placed.keys()].sort()).toEqual(['org:', 'sys:demo/api']);
        expect(at(placed, 'sys:demo/api')).toEqual([240, 0]);
    });

    it('puts a new node beside its nearest kept node, as the fresh layout does', () => {
        const before = map([
            ['sys:demo/api', [500, 500]],
            ['sys:demo/db', [-500, -500]],
        ]);
        const fresh = map([
            ['sys:demo/api', [1000, 1000]],
            ['sys:demo/db', [0, 0]],
            ['def:api-kill', [1130, 1000]],
        ]);
        const placed = keep(before, fresh);
        expect(at(placed, 'def:api-kill')).toEqual([630, 500]);
    });

    it('moves a new node outward until it lands on no other node', () => {
        // The new node would land on the spot of `below`, which the fresh
        // layout moved away: it goes further down from `top` instead.
        const before = map([
            ['top', [0, 0]],
            ['below', [0, 100]],
        ]);
        const fresh = map([
            ['top', [0, 0]],
            ['below', [400, 0]],
            ['new', [0, 100]],
        ]);
        const placed = keep(before, fresh);
        const [x, y] = at(placed, 'new');
        expect(x).toBe(0);
        expect(y).toBeGreaterThan(100);
        expect(closest(placed)).toBeGreaterThanOrEqual(1);
        expect(at(placed, 'below')).toEqual([0, 100]);
    });

    it('hangs a new node on another new node it sits next to', () => {
        const before = map([['sys:demo/api', [500, 500]]]);
        const fresh = map([
            ['sys:demo/api', [0, 0]],
            ['cmp:demo/api/web', [0, 150]],
            ['wl:demo/deployment/web', [0, 300]],
        ]);
        const placed = keep(before, fresh);
        expect(at(placed, 'cmp:demo/api/web')).toEqual([500, 650]);
        expect(at(placed, 'wl:demo/deployment/web')).toEqual([500, 800]);
    });

    it('takes the fresh layout as it is when no node was on the map before', () => {
        const before = map([['sys:demo/old', [10, 10]]]);
        const fresh = map([
            ['sys:demo/a', [0, 0]],
            ['sys:demo/b', [200, 0]],
        ]);
        expect(keep(before, fresh)).toEqual(fresh);
    });

    it('on a real layout, a new system and its experiment crowd no node and move none', () => {
        const node = (id: string, kind: string, parent: string | null = null): LayoutNode => ({
            id,
            kind,
            parent,
        });
        const nodes = [
            node('org:', 'org'),
            node('org:platform', 'org', 'org:'),
            node('ent:cif-0001', 'entity', 'org:platform'),
            node('ent:cif-0002', 'entity', 'org:platform'),
            node('sys:demo/api-worker', 'system', 'ent:cif-0001'),
            node('sys:demo/message-queue', 'system', 'ent:cif-0002'),
            node('wl:demo/statefulset/message-queue', 'workload', 'sys:demo/message-queue'),
            node('def:queue-dependency-loss', 'def'),
        ];
        const edges = [{ from: 'sys:demo/message-queue', to: 'def:queue-dependency-loss' }];
        const lay = (n: LayoutNode[], e: LayoutEdge[]) => spread(n, e, layoutStar(n, e));
        const before = lay(nodes, edges);
        const grown = [
            ...nodes,
            node('sys:demo/session-cache', 'system', 'ent:cif-0001'),
            node('def:cache-flush', 'def'),
        ];
        const more = [...edges, { from: 'sys:demo/session-cache', to: 'def:cache-flush' }];
        const placed = keep(before, lay(grown, more));
        for (const [id, p] of before) expect(at(placed, id), id).toEqual(p);
        expect(placed.size).toBe(grown.length);
        expect(closest(placed)).toBeGreaterThanOrEqual(1);
    });

    it('gives the same places whatever the order of the maps', () => {
        const before: [string, Point][] = [
            ['a', [0, 0]],
            ['b', [300, 0]],
        ];
        const fresh: [string, Point][] = [
            ['a', [0, 0]],
            ['b', [300, 0]],
            ['n1', [0, 130]],
            ['n2', [300, 130]],
            ['n3', [150, 260]],
        ];
        const one = keep(map(before), map(fresh));
        const other = keep(map([...before].reverse()), map([...fresh].reverse()));
        for (const id of one.keys()) expect(at(other, id), id).toEqual(at(one, id));
        expect(other.size).toBe(one.size);
    });
});
