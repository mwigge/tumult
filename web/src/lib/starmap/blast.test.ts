import { describe, expect, it } from 'vitest';

import type { StarBlast, StarNode } from '../types';
import { blastNote, blastNotes, blastText, layoutBlast, listBlast } from './blast';

// The view of a blast radius: where the nodes stand, what is written under
// them, and how a screen reader hears them. Which nodes there are comes from
// the API (pinned by the `blast_radius` tests of tumult-api).

const node = (id: string, kind = 'service') =>
    ({ id, kind, label: id.replace(/^.*[:/]/, '') }) as StarNode;

const TARGET = node('svc:demo-postgres');
const SAME = node('sys:demo/demo-postgres', 'system');
const STEPS: Record<string, number> = {
    'svc:demo-app': 1,
    'svc:order-archive': 1,
    'svc:api-worker': 2,
    'svc:batch-worker': 2,
    'svc:demo-agent': 2,
    'svc:demo-traffic': 2,
    'svc:checkout': 3,
    'svc:cdn-edge': 4,
};
const DEMO: StarBlast = {
    total: 8,
    direct: 2,
    steps: STEPS,
    same: [SAME.id],
    parts: [],
    depth: 4,
    map_env: null,
};
const NODES = [...Object.keys(STEPS).map((id) => node(id)), TARGET, SAME];
const EDGES = [
    ['demo-app', 'demo-postgres'],
    ['order-archive', 'demo-postgres'],
    ['api-worker', 'order-archive'],
    ['batch-worker', 'order-archive'],
    ['demo-agent', 'demo-app'],
    ['demo-traffic', 'demo-app'],
    ['checkout', 'api-worker'],
    ['cdn-edge', 'checkout'],
].map(([from, to]) => ({ from: `svc:${from}`, to: `svc:${to}` }));

const place = (width: number, nodes = NODES, blast = DEMO, edges = EDGES) =>
    layoutBlast(nodes, edges, TARGET.id, blast, width);

describe('the places of a blast radius', () => {
    it('go away from the target with the steps, to the right on a wide canvas', () => {
        const { at } = place(1100);
        const x = (id: string) => at.get(id)?.[0] ?? NaN;
        expect(x(SAME.id)).toBe(x(TARGET.id));
        for (const e of EDGES) expect(x(e.from), e.from).toBeGreaterThan(x(e.to));
    });

    it('go down on a narrow canvas', () => {
        const { at } = place(320);
        const y = (id: string) => at.get(id)?.[1] ?? NaN;
        expect(y(SAME.id)).toBe(y(TARGET.id));
        for (const e of EDGES) expect(y(e.from), e.from).toBeGreaterThan(y(e.to));
    });

    it('leave room for each node and its caption', () => {
        const many = Array.from({ length: 24 }, (_, i) => node(`svc:s${i}`));
        const steps = Object.fromEntries(many.map((n) => [n.id, 1]));
        const crowd = { ...DEMO, steps, same: [] };
        for (const width of [320, 1100]) {
            for (const { at } of [place(width), place(width, [...many, TARGET], crowd, [])]) {
                const spots = [...at.values()];
                spots.forEach((a, i) =>
                    spots.slice(i + 1).forEach((b) => {
                        const clear = Math.abs(a[0] - b[0]) >= 90 || Math.abs(a[1] - b[1]) >= 80;
                        expect(clear, `${a} and ${b} at ${width}`).toBe(true);
                    }),
                );
            }
        }
    });

    it('do not depend on the order of the nodes', () => {
        const turned = place(1100, [...NODES].reverse(), DEMO, [...EDGES].reverse());
        for (const [id, spot] of place(1100).at) expect(turned.at.get(id)).toEqual(spot);
    });

    it('keep the lines of one parent together', () => {
        const { at } = place(1100);
        const y = (name: string) => at.get(`svc:${name}`)?.[1] ?? NaN;
        const upper = Math.max(y('demo-agent'), y('demo-traffic'));
        expect(upper).toBeLessThan(Math.min(y('api-worker'), y('batch-worker')));
    });
});

describe('the words of a blast radius', () => {
    it('say how each node stands to the target', () => {
        const notes = blastNotes(NODES, TARGET.id, DEMO);
        expect(notes.get(TARGET.id)).toBe('the target, service');
        expect(notes.get(SAME.id)).toBe('possibly the same, system');
        expect(blastNote(TARGET, TARGET.id, DEMO)).toBe('the target');
        expect(notes.get('svc:demo-app')).toBe('directly');
        expect(notes.get('svc:cdn-edge')).toBe('4 steps away');
        const parts = { ...DEMO, parts: ['svc:demo-app'], steps: {} };
        expect(blastNote(node('svc:demo-app'), TARGET.id, parts)).toBe('a part of the target');
    });

    it('list the target, its twin, and then the nearest first', () => {
        const names = listBlast([...NODES].reverse(), TARGET.id, DEMO).map((n) => n.id);
        expect(names).toEqual([
            TARGET.id,
            SAME.id,
            'svc:demo-app',
            'svc:order-archive',
            'svc:api-worker',
            'svc:batch-worker',
            'svc:demo-agent',
            'svc:demo-traffic',
            'svc:checkout',
            'svc:cdn-edge',
        ]);
    });

    it('read the whole view to a reader who can not see it', () => {
        expect(blastText(NODES, TARGET.id, DEMO)).toBe(
            'Blast radius of demo-postgres. 8 systems depend on demo-postgres, 2 of them directly. ' +
                'directly: demo-app, order-archive. ' +
                '2 steps away: api-worker, batch-worker, demo-agent, demo-traffic. ' +
                '3 steps away: checkout. 4 steps away: cdn-edge.',
        );
    });
});
