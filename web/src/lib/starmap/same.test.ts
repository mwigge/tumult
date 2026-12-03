import { describe, expect, it } from 'vitest';

import type { StarSamePair, StarSameReason } from '../types.js';
import { sameAs, sameReasonText } from './same.js';

const checkout: StarSamePair = {
    a: 'svc:checkout',
    b: 'svc:checkout-svc',
    reasons: [
        { signal: 'k8s_deployment', value: 'shop/checkout', shared: 1, of: 1 },
        { signal: 'name', value: 'checkout', shared: null, of: null },
    ],
};

const database: StarSamePair = {
    a: 'ext:payments-db',
    b: 'svc:payments-db',
    reasons: [{ signal: 'peer_name', value: 'paymentsdb', shared: null, of: null }],
};

const map = { possibly_same: { pairs: [checkout, database], truncated: false } };

describe('possibly the same', () => {
    it('lists the other node of each pair a node is in, with the reasons in words', () => {
        expect(sameAs(map, 'svc:checkout')).toEqual([
            {
                other: 'svc:checkout-svc',
                reasons: [
                    'both report the Kubernetes deployment shop/checkout',
                    'their names match once case, separators and one suffix such as -svc are left out (checkout)',
                ],
            },
        ]);
        expect(sameAs(map, 'svc:checkout-svc').map((s) => s.other)).toEqual(['svc:checkout']);
        expect(sameAs(map, 'svc:payments-db').map((s) => s.other)).toEqual(['ext:payments-db']);
    });

    it('lists nothing for a node in no pair, or with no map', () => {
        expect(sameAs(map, 'svc:api')).toEqual([]);
        expect(sameAs(null, 'svc:checkout')).toEqual([]);
    });

    it('says each reason in plain words', () => {
        const reason = (over: Partial<StarSameReason>): StarSameReason => ({
            signal: 'name',
            value: null,
            shared: null,
            of: null,
            ...over,
        });
        expect(
            sameReasonText(
                reason({ signal: 'k8s_deployment', value: 'shop/cart', shared: 2, of: 3 }),
            ),
        ).toBe('both report the Kubernetes deployment shop/cart and 1 more');
        expect(sameReasonText(reason({ signal: 'peer_name', value: 'paymentsdb' }))).toBe(
            'a service and an external peer have the same name (paymentsdb)',
        );
        expect(sameReasonText(reason({ signal: 'call_neighbours', shared: 4, of: 5 }))).toBe(
            'they share 4 of 5 call neighbours',
        );
    });
});
