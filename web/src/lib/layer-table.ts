// The coverage by layer: when a place of a service was seen last.
import type { LayerCoverage, LayerGap, LayerPlace, ServiceLayers } from './types';

/** When the state of `place` is from; `null` for a state that no check and
    no signal made. */
export function seenAt({ state, checked_ns, recorded_ns }: LayerPlace): number | null {
    if (state === 'checked' || state === 'stale') return checked_ns;
    return state === 'recorded' ? recorded_ns : null;
}

/** Every gap of the table; none while it is not read yet. */
export const gapsOf = (coverage: LayerCoverage | null): LayerGap[] =>
    (coverage?.targets ?? []).flatMap(({ gaps }) => gaps);

/** The gap `gap` of several services in one sentence. The environment stands
    once when they share it, else behind each name. */
function ofSeveral(gap: LayerGap, services: ServiceLayers[], days: number): LayerGap {
    const shared = new Set(services.map(({ environment }) => environment)).size === 1;
    const at = shared && services[0].environment ? ` in ${services[0].environment}` : '';
    const names = services
        .map(({ target, environment }) =>
            shared ? target : `${target} (${environment ?? 'no environment'})`,
        )
        .join(', ');
    const these = `these ${services.length} services${at}`;
    if (gap.rule === 'never_from_outside') {
        const text = `In the last ${days} days, no test used ${these} as a user does: ${names}.`;
        return { ...gap, text };
    }
    return {
        ...gap,
        text: `Tests of ${these} failed in the last ${days} days, and Tumult has no metrics, logs or traces of them: ${names}.`,
        what_to_do: 'Send telemetry under these names, or add a check of their status.',
    };
}

/** Each kind of gap of the table once, with the names of its services. The
    gap of one service reads as the daemon wrote it. */
export function gapsTogether({ targets, days }: LayerCoverage): LayerGap[] {
    return (['never_from_outside', 'nothing_says_why'] as const).flatMap((rule) => {
        const services = targets.filter(({ gaps }) => gaps.some((gap) => gap.rule === rule));
        const gap = services[0]?.gaps.find((gap) => gap.rule === rule);
        if (!gap) return [];
        return services.length === 1 ? [gap] : [ofSeveral(gap, services, days)];
    });
}
