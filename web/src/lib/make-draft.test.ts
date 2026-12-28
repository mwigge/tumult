import { afterEach, expect, test, vi } from 'vitest';

import { api } from './api';
import { draftOf } from './make-draft';
import type { MadeDraft } from './types';

afterEach(() => void vi.restoreAllMocks());

test('a candidate becomes its draft, or the reason of the daemon', async () => {
    const made = vi.spyOn(api, 'makeDraft');
    made.mockResolvedValue({ valid: true, id: 'draft-1', registry_id: 'reg-1' } as MadeDraft);
    await expect(draftOf('cand-1')).resolves.toMatchObject({ registry_id: 'reg-1' });
    expect(made).toHaveBeenCalledWith('cand-1');
    made.mockResolvedValue({ valid: false, error: 'docker is missing' });
    await expect(draftOf('cand-1')).rejects.toThrow('docker is missing');
});
