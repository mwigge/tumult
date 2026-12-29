import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import {
    affectsText,
    dependsText,
    mapHref,
    oneList,
    sameText,
    targetNames,
    throughText,
} from './blast-radius';
import ScopeSummary from './components/ScopeSummary.svelte';
import type { DryRunScope, TargetNode } from './types';

// What a plan aims at and what depends on it, in words. The numbers and the
// nodes come from the API (pinned by the `blast_radius` tests of tumult-api).

const DEMO: DryRunScope = {
    blast_radius: null,
    actions: ['pause', 'unpause'].map((verb) => ({
        step: `${verb}-postgres`,
        provider: 'tumult-containers',
        action: `${verb}-container`,
        targets: { container_id: 'demo-postgres' },
    })),
    guards: [],
    max_concurrent_faults: null,
    only_measures: false,
    target: { system: 'demo-postgres', environment: 'demo' },
    affects: { targets: [{ name: 'demo-postgres', namespace: null }], steps_without_target: 0 },
};

const affecting = (names: string[], without: number, declared = false): DryRunScope => ({
    ...DEMO,
    target: declared ? DEMO.target : null,
    affects: {
        targets: names.map((name) => ({ name, namespace: null })),
        steps_without_target: without,
    },
});

const node = (more: Partial<TargetNode>): TargetNode => ({
    id: 'svc:demo-postgres',
    kind: 'service',
    label: 'demo-postgres',
    total: 0,
    direct: 0,
    depth: 1,
    map_env: 'demo',
    dependants: [],
    ...more,
});

describe('what a plan affects', () => {
    it('counts the targets, not the steps', () => {
        expect(affectsText(DEMO)).toBe('Affects 1 target: demo-postgres.');
        expect(affectsText(affecting(['db', 'cache'], 0))).toBe('Affects 2 targets: db, cache.');
    });

    it('says that there may be more when a step names no target', () => {
        expect(affectsText(affecting(['db'], 1))).toBe(
            'Affects 1 target: db. 1 step names no target, so there may be more.',
        );
        expect(affectsText(affecting(['db'], 2))).toContain('2 steps name no target');
    });

    it('never says 0 targets for a plan with a fault', () => {
        expect(affectsText(affecting([], 2))).toBe(
            'No step names a target, so what this plan affects is not known.',
        );
        expect(affectsText(affecting([], 2, true))).toBe(
            'No step names a target. The definition declares one.',
        );
    });

    it('says that no step reaches a target when the steps only wait', () => {
        expect(affectsText(affecting([], 0))).toBe('No step reaches a target.');
    });

    it('names the namespace of a target that has one', () => {
        const scope = affecting([], 0);
        scope.affects.targets = [{ name: 'web', namespace: 'shop' }];
        expect(affectsText(scope)).toBe('Affects 1 target: web in shop.');
    });

    it('is on the panel with the declared target and the argument of each step', () => {
        const said = render(ScopeSummary, { props: { scope: DEMO, env: 'demo' } }).body;
        expect(said).toContain('Affects 1 target: demo-postgres.');
        expect(said).toContain('container_id: demo-postgres');
        expect(said.replace(/<[^>]*>/g, '')).toContain('Declared target: demo-postgres in demo');
        expect(said).not.toContain('0 targets');
    });
});

describe('the names the Star Map is asked for', () => {
    it('are those of the steps and the declared one, each once', () => {
        expect(targetNames(DEMO)).toEqual(['demo-postgres']);
        expect(targetNames(affecting(['db'], 0, true))).toEqual(['db', 'demo-postgres']);
        expect(targetNames(affecting([], 1))).toEqual([]);
    });

    it('are at most the ten that one request takes', () => {
        const many = Array.from({ length: 12 }, (_, n) => `t${n}`);
        expect(targetNames(affecting(many, 0))).toEqual(many.slice(0, 10));
    });
});

describe('what depends on a target', () => {
    it('is counted, with how much of it is direct', () => {
        expect(dependsText('db', node({ total: 7, direct: 2 }))).toBe(
            '7 systems depend on db, 2 of them directly.',
        );
        expect(dependsText('db', node({ total: 2, direct: 2 }))).toBe(
            '2 systems depend on db directly.',
        );
        expect(dependsText('db', node({ total: 1, direct: 1 }))).toBe(
            '1 system depends on db directly.',
        );
    });

    it('does not promise that there is none', () => {
        expect(dependsText('db', node({}))).toBe(
            'The Star Map shows nothing that depends on db. That does not mean that nothing does.',
        );
    });

    it('says through what it depends', () => {
        const one = { id: 'svc:a', kind: 'service' as const, label: 'a', hops: 1, through: null };
        expect(throughText(one)).toBe('directly');
        expect(throughText({ ...one, hops: 2, through: 'b' })).toBe('through b');
    });

    it('says when the nodes are only possibly the same', () => {
        const system = node({ id: 'sys:demo/demo-postgres', kind: 'system' });
        expect(sameText('demo-postgres', [node({}), system])).toBe(
            'The Star Map has 2 nodes of this name: the service svc:demo-postgres and the ' +
                'system sys:demo/demo-postgres. They are possibly the same: nothing joins them.',
        );
        expect(sameText('demo_postgres', [node({})])).toBe(
            'The Star Map has no demo_postgres. The service demo-postgres is possibly the same.',
        );
        expect(sameText('demo-postgres', [node({})])).toBeNull();
    });

    const app = {
        id: 'svc:app',
        kind: 'service' as const,
        label: 'app',
        hops: 2,
        through: 'cache',
    };
    const web = { ...app, id: 'svc:web', label: 'web', hops: 3, through: 'app' };

    it('is one list when two nodes have the name, each system once and by its shortest way', () => {
        const service = node({ total: 2, direct: 0, dependants: [app, web] });
        const near = { ...app, hops: 1, through: null };
        const job = { ...near, id: 'svc:job', label: 'job' };
        const outside = node({ id: 'ext:db', total: 2, direct: 2, dependants: [job, near] });
        expect(oneList([service, outside])).toEqual([
            { ...service, total: 3, direct: 2, dependants: [near, job, web] },
        ]);
    });

    it('stays a list for each node when one is cut, for its rest cannot be counted', () => {
        const cut = node({ total: 9, direct: 1, dependants: [app] });
        const whole = node({ id: 'ext:db', total: 1, direct: 0, dependants: [app] });
        expect(oneList([cut, whole])).toEqual([cut, whole]);
        expect(oneList([cut])).toEqual([cut]);
    });

    it('links to the view of the blast radius in the environment of the plan', () => {
        expect(mapHref(node({}), 'demo')).toBe(
            '/starmap?view=blast&focus=svc%3Ademo-postgres&env=demo',
        );
        expect(mapHref(node({}), null)).toBe('/starmap?view=blast&focus=svc%3Ademo-postgres');
    });
});
