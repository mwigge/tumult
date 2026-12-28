// From a suggested test to a draft that a run can be asked for of.

import { api } from './api';
import type { DraftDetail } from './types';

/** Keep the draft of `candidate`, or find the one there is. */
export async function draftOf(candidate: string): Promise<DraftDetail> {
    const made = await api.makeDraft(candidate);
    if (!made.valid) throw new Error(`The daemon would not run it: ${made.error}`);
    return made;
}
