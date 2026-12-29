// The blast radius of a plan in words: what its steps aim at, and what the
// Star Map knows to depend on that. The API names the targets, counts them
// and says which node of the map each one is; nothing is guessed here.

import { KIND_NAME } from './starmap/style';
import type { DryRunScope, MapDependant, TargetNode } from './types';

/** Most targets one request to the Star Map takes. */
const MAX_TARGETS = 10;

const counted = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** How many different targets the steps of a plan aim at, and which. */
export function affectsText(scope: DryRunScope): string {
    const { targets, steps_without_target: without } = scope.affects;
    if (targets.length === 0) {
        if (without === 0) return 'No step reaches a target.';
        if (scope.target) return 'No step names a target. The definition declares one.';
        return 'No step names a target, so what this plan affects is not known.';
    }
    const names = targets.map((t) => (t.namespace ? `${t.name} in ${t.namespace}` : t.name));
    const said = `Affects ${counted(targets.length, 'target', 'targets')}: ${names.join(', ')}.`;
    if (without === 0) return said;
    const steps = counted(without, 'step names', 'steps name');
    return `${said} ${steps} no target, so there may be more.`;
}

/** The names the Star Map is asked for: those of the steps, then the declared one. */
export function targetNames(scope: DryRunScope): string[] {
    const names = scope.affects.targets.map((t) => t.name);
    if (scope.target) names.push(scope.target.system);
    return [...new Set(names)].slice(0, MAX_TARGETS);
}

/** How many systems depend on `target`, as its node `node` on the map says. */
export function dependsText(target: string, node: Pick<TargetNode, 'total' | 'direct'>): string {
    if (node.total === 0) {
        return (
            `The Star Map shows nothing that depends on ${target}. ` +
            'That does not mean that nothing does.'
        );
    }
    const said = `${counted(node.total, 'system depends', 'systems depend')} on ${target}`;
    if (node.direct === node.total) return `${said} directly.`;
    return `${said}, ${node.direct} of them directly.`;
}

/** How a system depends on the target: directly, or through another one. */
export function throughText(one: MapDependant): string {
    return one.through === null ? 'directly' : `through ${one.through}`;
}

/**
 * What to say when the nodes of the map are not surely the target: two nodes
 * have its name, or the only one spells it in another way. Null otherwise.
 */
export function sameText(
    target: string,
    nodes: Pick<TargetNode, 'id' | 'kind' | 'label'>[],
): string | null {
    if (nodes.length > 1) {
        const each = nodes.map((n) => `the ${KIND_NAME[n.kind]} ${n.id}`).join(' and ');
        return (
            `The Star Map has ${nodes.length} nodes of this name: ${each}. ` +
            'They are possibly the same: nothing joins them.'
        );
    }
    const [only] = nodes;
    if (!only || only.label === target) return null;
    return (
        `The Star Map has no ${target}. ` +
        `The ${KIND_NAME[only.kind]} ${only.label} is possibly the same.`
    );
}

/**
 * The nodes of one target as one list, each system once and by its shortest
 * way. They stay apart when a list is cut: what is not in it can not be told
 * from what is in another.
 */
export function oneList(nodes: TargetNode[]): TargetNode[] {
    const [first] = nodes;
    if (!first || nodes.some((n) => n.total > n.dependants.length)) return nodes;
    const nearest = new Map<string, MapDependant>();
    for (const one of nodes.flatMap((n) => n.dependants)) {
        const known = nearest.get(one.id);
        if (!known || one.hops < known.hops) nearest.set(one.id, one);
    }
    const dependants = [...nearest.values()].sort(
        (a, b) => a.hops - b.hops || a.label.localeCompare(b.label),
    );
    const direct = dependants.filter((one) => one.hops === 1).length;
    return [{ ...first, total: dependants.length, direct, dependants }];
}

/** The Star Map with the blast radius of `node`, as the plan for `env` names it. */
export function mapHref(node: Pick<TargetNode, 'id'>, env: string | null): string {
    const params = new URLSearchParams({ view: 'blast', focus: node.id });
    if (env) params.set('env', env);
    return `/starmap?${params}`;
}
