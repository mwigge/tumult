// Keep the Star Map still across a reload. A node that was on the map
// stays where it was, and a node that left is dropped. A new node goes
// beside the placed node it is closest to in a fresh layout of the new
// map, at the same offset, so it lands near what it links to. It then
// moves outward until it is clear of every other node. Pure, with no
// randomness: the same maps give the same places.

import { RISE, SPACING } from './force.js';
import type { Point } from './layout.js';

/** Most steps a new node takes outward to find a free place. */
const TRIES = 60;
/** Length of one of those steps. */
const STEP = SPACING / 2;
/** Slack over the room of a node, so rounding never makes two touch. */
const NEED = 1 + 0.5 / SPACING;

const round = (v: number) => Math.round(v * 100) / 100;

const distance = (a: Point, b: Point) => Math.hypot(a[0] - b[0], a[1] - b[1]);

/** Whether `p` is closer to `q` than a node and its caption allow. */
const crowds = (p: Point, q: Point) =>
    Math.hypot((p[0] - q[0]) / SPACING, (p[1] - q[1]) / RISE) < NEED;

const point = (places: Map<string, Point>, id: string): Point => places.get(id) ?? [0, 0];

/** The placed node a new node is closest to in the fresh layout, and how far. */
interface Near {
    anchor: string;
    d: number;
}

/** Take `other` as the anchor of `id` when it is closer; a tie goes to the smaller id. */
function consider(near: Map<string, Near>, id: string, other: string, fresh: Map<string, Point>) {
    const d = distance(point(fresh, id), point(fresh, other));
    const now = near.get(id);
    if (now && (d > now.d || (d === now.d && other > now.anchor))) return;
    near.set(id, { anchor: other, d });
}

/** The new node to place next: the one closest to its anchor; a tie goes to the smaller id. */
function nextOf(near: Map<string, Near>): string {
    let best = { id: '', d: Infinity };
    for (const [id, { d }] of near) {
        if (d < best.d || (d === best.d && id < best.id)) best = { id, d };
    }
    return best.id;
}

/** From `start`, step along `way` until no placed node is in the way. */
function clearSpot(start: Point, way: Point, placed: Map<string, Point>): Point {
    let at = start;
    for (let step = 0; step < TRIES; step += 1) {
        const taken = [...placed.values()].some((p) => crowds(at, p));
        if (!taken) return at;
        at = [at[0] + way[0] * STEP, at[1] + way[1] * STEP];
    }
    return at;
}

/** Where `id` goes: its offset from `anchor` in the fresh layout, from where `anchor` is now. */
function placeNew(
    id: string,
    anchor: string,
    fresh: Map<string, Point>,
    placed: Map<string, Point>,
): Point {
    const own = point(fresh, id);
    const from = point(fresh, anchor);
    const offset: Point = [own[0] - from[0], own[1] - from[1]];
    const length = Math.hypot(offset[0], offset[1]);
    const way: Point = length > 1e-6 ? [offset[0] / length, offset[1] / length] : [0, 1];
    const base = point(placed, anchor);
    const spot = clearSpot([base[0] + offset[0], base[1] + offset[1]], way, placed);
    return [round(spot[0]), round(spot[1])];
}

/**
 * Places for the nodes `ids` of the map after a reload, given `before`,
 * the places of the map on screen. `layout` lays the new map out afresh.
 * It runs only when a node is new, as it takes long on a large map. With
 * no node in common the fresh layout is used as it is.
 */
export function keepPlaces(
    before: Map<string, Point>,
    ids: string[],
    layout: () => Map<string, Point>,
): Map<string, Point> {
    if (ids.every((id) => before.has(id))) {
        return new Map(ids.map((id): [string, Point] => [id, point(before, id)]));
    }
    const fresh = layout();
    const placed = new Map<string, Point>();
    for (const id of ids) {
        if (before.has(id)) placed.set(id, point(before, id));
    }
    if (placed.size === 0) return fresh;
    const near = new Map<string, Near>();
    for (const id of ids.filter((id) => !placed.has(id))) {
        for (const other of placed.keys()) consider(near, id, other, fresh);
    }
    while (near.size > 0) {
        const id = nextOf(near);
        const anchor = near.get(id)?.anchor ?? '';
        placed.set(id, placeNew(id, anchor, fresh, placed));
        near.delete(id);
        for (const other of near.keys()) consider(near, other, id, fresh);
    }
    return new Map(ids.map((id): [string, Point] => [id, point(placed, id)]));
}
