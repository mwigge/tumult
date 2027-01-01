// The coverage by layer: when a place of a service was seen last.
import type { LayerCoverage, LayerGap, LayerPlace } from './types';

/** When the state of `place` is from; `null` for a state that no check and
    no signal made. */
export function seenAt({ state, checked_ns, recorded_ns }: LayerPlace): number | null {
    if (state === 'checked' || state === 'stale') return checked_ns;
    return state === 'recorded' ? recorded_ns : null;
}

/** Every gap of the table; none while it is not read yet. */
export const gapsOf = (coverage: LayerCoverage | null): LayerGap[] =>
    (coverage?.targets ?? []).flatMap(({ gaps }) => gaps);
