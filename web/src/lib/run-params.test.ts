import { describe, expect, it } from 'vitest';

import { paramsText, planVars, runContext } from './run-params';

// `params_json` comes from the API as a JSON object, or null for a run
// started without vars (pinned by the API tests of tumult-api).

describe('the parameters of a run', () => {
    it('gives the vars of the object to read the planned scope with', () => {
        expect(planVars({ region: 'eu-north', replicas: '3' })).toEqual({
            region: 'eu-north',
            replicas: '3',
        });
    });

    it('leaves out a parameter that is not a string', () => {
        expect(planVars({ region: 'eu-north', depth: 3, dry: true })).toEqual({
            region: 'eu-north',
        });
    });

    it('gives no vars for a run without parameters', () => {
        expect(planVars(null)).toEqual({});
    });

    it('prints the object as indented JSON for the approvals detail', () => {
        const text = paramsText({ region: 'eu-north' });
        expect(text).toBe('{\n  "region": "eu-north"\n}');
        expect(text).not.toContain('[object Object]');
    });

    it('prints a dash for a run without parameters', () => {
        expect(paramsText(null)).toBe('—');
    });
});

describe('the environment and the target a run was asked for', () => {
    const audit = (event: string, detail: string | null) => ({
        run_id: 'r',
        at_ns: 1,
        event,
        detail,
        actor: null,
    });

    it('are read from its audit trail', () => {
        const trail = [
            audit('requested', 'tier T3'),
            audit('requested_context', '{"env":"demo","target":"db"}'),
        ];
        expect(runContext(trail)).toEqual({ env: 'demo', target: 'db' });
        const open = [audit('requested_context', '{"env":"demo","target":null}')];
        expect(runContext(open)).toEqual({ env: 'demo', target: undefined });
    });

    it('are left out for a run that kept none', () => {
        expect(runContext([])).toEqual({});
        expect(runContext([audit('requested_context', 'not json')])).toEqual({});
        expect(runContext([audit('requested_context', null)])).toEqual({});
    });
});
