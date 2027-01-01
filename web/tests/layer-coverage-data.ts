// An answer of `GET /api/coverage/layers` with each state of a place.

/** A place of a service: its state, and when it is from. */
type Seen = [state: string, atNs?: number];

export const outsideGap = (target: string) => ({
    rule: 'never_from_outside',
    text: `In the last 30 days, no test of ${target} in staging used it as a user does.`,
    what_to_do: 'Add a check of a page or a request.',
    guide: 'https://tumult.rs/guides/read-the-evidence.html#add-a-check-from-outside',
});

const place = (layer: string, [state, atNs]: Seen) => ({
    layer,
    state,
    checked_ns: state === 'checked' || state === 'stale' ? (atNs ?? null) : null,
    recorded_ns: state === 'recorded' ? (atNs ?? null) : null,
});

/** A service in staging, seen from outside, told and inside. */
export const service = (target: string, seen: [Seen, Seen, Seen], gaps: unknown[] = []) => ({
    target,
    environment: 'staging',
    places: ['black', 'grey', 'white'].map((layer, i) => place(layer, seen[i])),
    gaps,
});

/** Three services as of `nowNs`: one with a gap comes first. */
export function layerCoverage(nowNs: number) {
    const ago = (days: number) => nowNs - days * 86_400e9;
    return {
        as_of_ns: nowNs,
        days: 30,
        targets: [
            service(
                'orders',
                [['gap'], ['checked', ago(2)], ['recorded', ago(1)]],
                [outsideGap('orders')],
            ),
            service('payments', [['checked', ago(5)], ['none'], ['none']]),
            service('legacy', [['not_recorded'], ['not_said'], ['stale', ago(40)]]),
        ],
    };
}
