import { describe, expect, test } from 'vitest';

import { pastText, quietText } from './expected';
import type { ExpectedLimits } from './types';

const answer = (over: Partial<ExpectedLimits> = {}): ExpectedLimits => ({
    as_of_ns: 1,
    expected: [],
    with_limit: 0,
    without_limit: 0,
    past: 0,
    has_hours: true,
    ...over,
});

describe('with no service that is expected to pass its limit', () => {
    test('the line says how many were looked at, and that this is no proof', () => {
        const { text } = quietText(answer({ with_limit: 3, without_limit: 2 }), false);
        expect(text).toBe(
            'No service is expected to pass its limit in the next 7 days. Tumult looked at 3 services with a limit. No warning does not mean that all is well.',
        );
        const one = quietText(answer({ with_limit: 1 }), false).text;
        expect(one).toContain('looked at 1 service with a limit.');
    });

    test('a missing limit, a short history and a missing tool each lead to the guide', () => {
        const none = quietText(answer({ without_limit: 2, has_hours: true }), false);
        expect(none.text).toContain('no service has a limit');
        expect(none.link.href).toContain('#turn-it-on');
        const short = quietText(answer(), false);
        expect(short.text).toContain('three weeks');
        const noTool = quietText(answer({ has_hours: false }), false);
        expect(noTool.text).toContain('no connected tool sends');
        expect(noTool.link.label).toBe('What is needed');
    });

    test('a filter that fits nothing does not say that no tool is connected', () => {
        const { text } = quietText(answer({ has_hours: false }), true);
        expect(text).toContain('for this service or environment');
        expect(text).not.toContain('no connected tool');
    });
});

test('a service that is past its limit is counted, and none is silence', () => {
    expect(pastText(answer())).toBeNull();
    expect(pastText(answer({ past: 1 }))).toBe('1 service is past its limit already.');
    expect(pastText(answer({ past: 2 }))).toBe('2 services are past their limit already.');
});
