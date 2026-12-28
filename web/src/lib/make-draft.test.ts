import { afterEach, expect, test, vi } from 'vitest';

import { api } from './api';
import { draftOf } from './make-draft';
import type { MadeDraft } from './types';

afterEach(() => void vi.restoreAllMocks());

test('a candidate becomes the page of its draft, or the reason of the daemon', async () => {
    const made = vi.spyOn(api, 'makeDraft');
    made.mockResolvedValue({ valid: true, id: 'draft-1', version: 2 } as MadeDraft);
    await expect(draftOf('cand-1')).resolves.toBe('/drafts/draft-1?version=2');
    expect(made).toHaveBeenCalledWith('cand-1');
    made.mockResolvedValue({ valid: false, error: 'docker is missing' });
    await expect(draftOf('cand-1')).rejects.toThrow('docker is missing');
});
