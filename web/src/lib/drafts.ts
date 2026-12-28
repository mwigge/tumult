// The drafts of experiments: the words and the links of their page.

import type { DraftDetail, DryRunResponse } from './types.js';

/** The page of the suggested test `candidate`. A look at it keeps nothing. */
export const testHref = (candidate: string): string => `/drafts/${encodeURIComponent(candidate)}`;

/** Whether the page of a draft shows a suggested test, by the id in its address. */
export const isCandidate = (id: string): boolean => id.startsWith('cand-');

/** What the button that starts a test does to `target`. */
export function startText(dry: DryRunResponse | null, target: string | null): string {
    if (dry?.valid && dry.needs_approval === false) return 'The test starts at once.';
    return `The button asks for the run. Nothing happens to ${target ?? 'the service'} before the run is approved.`;
}

/** Who a draft is for, and whether an agent asked for it. */
export function draftedBy(draft: Pick<DraftDetail, 'drafted_by' | 'client'>): string {
    return draft.client === null
        ? `Drafted by ${draft.drafted_by}`
        : `Drafted by an agent for ${draft.drafted_by}`;
}

/** The page of one version of a draft. */
export function draftHref(draft: { id: string; version: number }): string {
    return `/drafts/${encodeURIComponent(draft.id)}?version=${draft.version}`;
}

/** New run with the draft picked, in its environment and on its target. */
export function newRunHref(
    draft: Pick<DraftDetail, 'registry_id' | 'environment' | 'target'>,
): string {
    const query = new URLSearchParams({
        registry_id: draft.registry_id,
        env: draft.environment,
    });
    if (draft.target) query.set('target', draft.target);
    return `/runs/new?${query}`;
}
