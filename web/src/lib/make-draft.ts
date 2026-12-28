// From a candidate of the generator to the page of its draft.

import { api } from './api';
import { draftHref } from './drafts';

/** Make the draft of `candidate`; the address of its page. */
export async function draftOf(candidate: string): Promise<string> {
    const made = await api.makeDraft(candidate);
    if (!made.valid) throw new Error(`The daemon would not run it: ${made.error}`);
    return draftHref(made);
}
