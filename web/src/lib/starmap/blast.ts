// The view of a blast radius on the Star Map: the target at one side, what
// depends on it directly beside it, and what is further away behind that, so
// that the steps are seen without a colour. Which nodes there are, and how
// many steps each is away, comes from the API. Pure: the same map gives the
// same places, so a reload moves nothing.

import { dependsText } from '../blast-radius.js';
import type { StarBlast, StarNode } from '../types.js';
import type { Point } from './layout.js';
import { VIEW_PAD } from './option.js';
import { KIND_NAME } from './style.js';

/** Room of a node with its caption, across and down, in pixels. */
const ACROSS = 104;
const DOWN = 88;
/** A canvas narrower than this has no room for the steps side by side. */
const NARROW = 700;
/** The least height of the canvas. */
const MIN_HEIGHT = 320;

type Ends = { from: string; to: string };

/** Where the nodes stand, and how high the canvas is that holds them. */
export interface BlastLayout {
    at: Map<string, Point>;
    height: number;
    /** The steps go down: the captions go above the nodes, off the arrows that end below them. */
    down: boolean;
}

const byLabel = (a: StarNode, b: StarNode) =>
    a.label === b.label ? (a.id < b.id ? -1 : 1) : a.label < b.label ? -1 : 1;

/** How far a node is from the target; what is a part of the target, or has its name, is at it. */
const stepsOf = (id: string, blast: StarBlast) => blast.steps[id] ?? 0;

/** What a node is to the target, in words. */
export function blastNote(n: StarNode, target: string, blast: StarBlast): string {
    if (n.id === target) return 'the target';
    if (blast.same.includes(n.id)) return 'possibly the same';
    if (blast.parts.includes(n.id)) return 'a part of the target';
    const steps = stepsOf(n.id, blast);
    return steps === 1 ? 'directly' : `${steps} steps away`;
}

/** The line under the name of each node: what it is to the target, with the kind of the two of one name. */
export function blastNotes(
    nodes: StarNode[],
    target: string,
    blast: StarBlast,
): Map<string, string> {
    const named = new Set([target, ...blast.same]);
    const note = (n: StarNode) => {
        const said = blastNote(n, target, blast);
        return named.has(n.id) ? `${said}, ${KIND_NAME[n.kind]}` : said;
    };
    return new Map(nodes.map((n) => [n.id, note(n)]));
}

/** The target, what has its name, its parts, then the others, nearest first. */
export function listBlast(nodes: StarNode[], target: string, blast: StarBlast): StarNode[] {
    const rank = (n: StarNode) => {
        if (n.id === target) return -3;
        if (blast.same.includes(n.id)) return -2;
        return blast.parts.includes(n.id) ? -1 : stepsOf(n.id, blast);
    };
    return [...nodes].sort((a, b) => rank(a) - rank(b) || byLabel(a, b));
}

/** The view in words, for a reader who cannot see it. */
export function blastText(nodes: StarNode[], target: string, blast: StarBlast): string {
    const name = nodes.find((n) => n.id === target)?.label ?? target;
    const rings = new Map<string, string[]>();
    for (const n of listBlast(nodes, target, blast)) {
        if (!(n.id in blast.steps)) continue;
        const note = blastNote(n, target, blast);
        rings.set(note, [...(rings.get(note) ?? []), n.label]);
    }
    const said = [...rings].map(([note, names]) => `${note}: ${names.join(', ')}.`);
    return [`Blast radius of ${name}.`, dependsText(name, blast), ...said].join(' ');
}

/**
 * The nodes in rings: the target with its parts and what has its name, then
 * one ring per step. In a ring the nodes follow the order of what they
 * depend on in the ring before, so that few lines cross.
 */
function ringsOf(nodes: StarNode[], edges: Ends[], target: string, blast: StarBlast): string[][] {
    const rings: string[][] = [];
    for (const n of listBlast(nodes, target, blast)) {
        const ring = stepsOf(n.id, blast);
        (rings[ring] ??= []).push(n.id);
    }
    const place = new Map((rings[0] ?? []).map((id, i): [string, number] => [id, i]));
    for (const ring of rings.slice(1)) {
        const near = (id: string) => {
            const before = edges
                .filter((e) => e.from === id && stepsOf(e.to, blast) < stepsOf(id, blast))
                .map((e) => place.get(e.to))
                .filter((p) => p !== undefined);
            return before.length ? before.reduce((sum, p) => sum + p, 0) / before.length : 0;
        };
        const wanted = new Map(ring.map((id) => [id, near(id)]));
        // A stable sort: what depends on one node stays in the order of the names.
        ring.sort((a, b) => (wanted.get(a) ?? 0) - (wanted.get(b) ?? 0));
        ring.forEach((id, i) => place.set(id, (i + 0.5) / ring.length));
    }
    return rings;
}

/** Places on two axes: along the steps, and beside each other in one ring. */
interface Room {
    /** The most nodes side by side. */
    beside: number;
    /** From one node to the next in a ring, and from one line of nodes to the next. */
    gap: Point;
}

/**
 * Where the nodes of one ring go, from `start` on. A ring with more nodes
 * than fit side by side takes more lines, each half a gap off the one
 * before, so that a line from the second passes between the first.
 */
function placeRing(ring: string[], start: number, room: Room): { spots: Point[]; end: number } {
    const lines = Math.ceil(ring.length / room.beside);
    const spots = ring.map((_, i): Point => {
        const line = i % lines;
        const slot = Math.floor(i / lines);
        const inLine = Math.ceil((ring.length - line) / lines);
        const shift = lines > 1 && line % 2 === 1 ? 0.25 : lines > 1 ? -0.25 : 0;
        const beside = (slot - (inLine - 1) / 2 + shift) * room.gap[0];
        return [beside, start + line * room.gap[1]];
    });
    return { spots, end: start + lines * room.gap[1] };
}

const round = (v: number) => Math.round(v * 100) / 100;

/**
 * Where each node of a blast radius stands on a canvas `width` pixels wide:
 * the steps go to the right, or down on a narrow one.
 */
export function layoutBlast(
    nodes: StarNode[],
    edges: Ends[],
    target: string,
    blast: StarBlast,
    width: number,
): BlastLayout {
    const rings = ringsOf(nodes, edges, target, blast);
    const narrow = width < NARROW;
    const across = Math.max(ACROSS, width - 2 * VIEW_PAD[0]);
    const room: Room = narrow
        ? { beside: Math.max(2, Math.floor(across / ACROSS) + 1), gap: [ACROSS, DOWN + 12] }
        : { beside: 6, gap: [DOWN, ACROSS] };
    if (narrow) room.gap[0] = Math.max(ACROSS, across / (room.beside - 0.5));
    const at = new Map<string, Point>();
    let start = 0;
    for (const ring of rings) {
        const { spots, end } = placeRing(ring ?? [], start, room);
        (ring ?? []).forEach((id, i) => at.set(id, spots[i]));
        start = end;
    }
    // On a wide canvas the steps share its width.
    const steps = start - room.gap[1];
    const pull = narrow || steps <= 0 ? 1 : Math.max(1, across / steps);
    for (const [id, [beside, along]] of at) {
        at.set(id, narrow ? [round(beside), round(along)] : [round(along * pull), round(beside)]);
    }
    const ys = [...at.values()].map((p) => p[1]);
    const tall = Math.max(...ys) - Math.min(...ys) + 2 * VIEW_PAD[1];
    return { at, height: Math.max(MIN_HEIGHT, Math.ceil(tall)), down: narrow };
}
