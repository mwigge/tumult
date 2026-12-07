// The client function of the register of information export: the request
// it sends, the file it gives back, and the faults of a refusal as the API
// lists them. `fetch` is the edge of the client, so it stands in for the
// daemon here.
import { afterEach, describe, expect, it, vi } from 'vitest';

import { api, ApiError, ExportRefused } from './api';

function answer(status: number, body: BodyInit, type = 'application/json'): string[] {
    const sent: string[] = [];
    vi.stubGlobal('fetch', async (url: string) => {
        sent.push(url);
        return new Response(body, { status, headers: { 'content-type': type } });
    });
    return sent;
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe('the B_06.01 file of the register of information', () => {
    it('is asked for the legal entity and comes back as its text', async () => {
        const csv = 'c0010,c0020\nF1,eba_TA:x28\n';
        const sent = answer(200, csv, 'text/csv; charset=utf-8');
        const file = await api.roiB0601('529900T8BM49AURSDO55');
        expect(await file.text()).toBe(csv);
        expect(sent).toEqual(['/api/roi/b_06.01.csv?lei=529900T8BM49AURSDO55']);
    });

    it('is asked for every legal entity when none is chosen', async () => {
        const sent = answer(200, 'c0010\n', 'text/csv');
        await api.roiB0601('');
        expect(sent).toEqual(['/api/roi/b_06.01.csv']);
    });

    it('is refused with the reason and each fault to fix', async () => {
        const faults = [
            "function 'cif-0002': no roi_code",
            "function 'cif-0003': no licensed activity",
        ];
        answer(409, JSON.stringify({ error: 'the function register is not exported', faults }));
        const refused = await api.roiB0601('529900T8BM49AURSDO55').catch((e) => e);
        expect(refused).toBeInstanceOf(ExportRefused);
        expect(refused).toBeInstanceOf(ApiError);
        expect(refused.status).toBe(409);
        expect(String(refused)).toBe('the function register is not exported');
        expect(refused.faults).toEqual(faults);
    });

    it('has no faults when the refusal lists none', async () => {
        answer(403, JSON.stringify({ error: 'insufficient role' }));
        const refused = await api.roiB0601('').catch((e) => e);
        expect(String(refused)).toBe('insufficient role');
        expect(refused.faults).toEqual([]);
    });
});
