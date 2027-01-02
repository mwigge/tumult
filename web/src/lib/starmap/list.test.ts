import { describe, expect, it } from 'vitest';
import type { StarNode } from '../types.js';
import { listNodes, twinEnvs } from './list.js';

const node = (id: string, kind: string, label: string, type?: string) =>
    ({
        id,
        kind,
        label,
        details: type ? [{ key: 'entity_type', values: [type] }] : [],
    }) as unknown as StarNode;

const nodes = [
    node('wl:demo/deployment/api', 'workload', 'api'),
    node('sys:demo/message-queue', 'system', 'message-queue'),
    node('org:', 'org', 'Company'),
    node('sys:demo/api-worker', 'system', 'api-worker'),
    node('ent:cif-0001', 'entity', 'cif-0001'),
];

describe('listNodes', () => {
    it('orders nodes from the centre outwards, then by label', () => {
        expect(listNodes(nodes, '').map((n) => n.id)).toEqual([
            'org:',
            'ent:cif-0001',
            'sys:demo/api-worker',
            'sys:demo/message-queue',
            'wl:demo/deployment/api',
        ]);
    });

    it('filters on label, id or kind, whatever the case', () => {
        expect(listNodes(nodes, 'QUEUE').map((n) => n.id)).toEqual(['sys:demo/message-queue']);
        expect(listNodes(nodes, 'cif-').map((n) => n.id)).toEqual(['ent:cif-0001']);
        expect(listNodes(nodes, ' workload ').map((n) => n.id)).toEqual(['wl:demo/deployment/api']);
        expect(listNodes(nodes, 'nothing')).toEqual([]);
    });

    it('finds a node by the word the list shows for it, and by its kind', () => {
        const some = [
            node('obj:1', 'workload', 'orders-7d9f', 'k8s.pod'),
            node('obj:2', 'workload', 'broker', 'container'),
            node('host:3', 'host', 'worker-1', 'k8s.node'),
        ];
        const found = (filter: string) => listNodes(some, filter).map((n) => n.id);
        expect(found('pod')).toEqual(['obj:1']);
        expect(found('Container')).toEqual(['obj:2']);
        expect(found('node')).toEqual(['host:3']);
        expect(found('workload')).toEqual(['obj:2', 'obj:1']);
    });

    it('does not reorder the list it is given', () => {
        const before = nodes.map((n) => n.id);
        listNodes(nodes, '');
        expect(nodes.map((n) => n.id)).toEqual(before);
    });
});

describe('twinEnvs', () => {
    const at = (id: string, kind: string, label: string, env: string | null) =>
        ({ ...node(id, kind, label), env }) as StarNode;

    it('names the environment of each node that shares its kind and name with another', () => {
        const twins = twinEnvs([
            at('sys:production/cdn', 'system', 'cdn', 'production'),
            at('sys:demo/cdn', 'system', 'cdn', 'demo'),
            at('sys:demo/ledger', 'system', 'ledger', 'demo'),
            at('svc:demo/cdn', 'service', 'cdn', 'demo'),
        ]);
        expect(Object.fromEntries(twins)).toEqual({
            'sys:production/cdn': 'production',
            'sys:demo/cdn': 'demo',
        });
    });

    it('needs no environment for a pod and a container of one name', () => {
        const pod = node('obj:1', 'workload', 'broker', 'k8s.pod');
        const container = node('obj:2', 'workload', 'broker', 'container');
        expect(twinEnvs([pod, container]).size).toBe(0);
        expect(twinEnvs([pod, { ...pod, id: 'obj:3' }]).size).toBe(2);
    });

    it('says so when a twin has no environment', () => {
        const twins = twinEnvs([
            at('sys:cdn', 'system', 'cdn', null),
            at('sys:demo/cdn', 'system', 'cdn', 'demo'),
        ]);
        expect(twins.get('sys:cdn')).toBe('no environment');
    });
});
