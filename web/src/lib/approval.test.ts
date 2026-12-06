import { describe, expect, it } from 'vitest';

import { dryRunBlocked, offersApprove } from './approval';
import type { CannotApprove, DryRunResponse, DryRunScope } from './types';

// The API says when no approval can release a gated run (`cannot_approve`,
// pinned by the API tests of tumult-api); the pages only read it.

const blocked: CannotApprove = {
    reason: 'approvers',
    hint: 'No one can complete the approval of this run.',
};

const scope: DryRunScope = {
    blast_radius: null,
    actions: [],
    guards: [],
    max_concurrent_faults: null,
};

type ValidDryRun = Extract<DryRunResponse, { valid: true }>;

const dryRun = (cannotApprove: CannotApprove | null | undefined): ValidDryRun => ({
    valid: true,
    registry_id: 'reg-1',
    plan: {
        title: 'pg-failover',
        description: '',
        tags: [],
        estimate: null,
        baseline: null,
        hypothesis: null,
        guards: [],
        method: [],
        rollbacks: [],
        controls: [],
        regulatory: null,
        blast_radius: null,
        scope,
    },
    execution_context: { env: 'dev', tier: 'T3', error: null, cannot_approve: cannotApprove },
});

describe('the approve button of a gated run', () => {
    it('is offered to a person who may decide, for a run an approval can release', () => {
        expect(offersApprove(true, null)).toBe(true);
        expect(offersApprove(true, undefined)).toBe(true);
    });

    it('is not offered for a run the API says no approval can release', () => {
        expect(offersApprove(true, blocked)).toBe(false);
    });

    it('is not offered to a person who may not decide', () => {
        expect(offersApprove(false, null)).toBe(false);
        expect(offersApprove(false, blocked)).toBe(false);
    });
});

describe('the dry run of a new run', () => {
    it('says why no one could approve the run it would ask for', () => {
        expect(dryRunBlocked(dryRun(blocked))).toEqual(blocked);
    });

    it('says nothing for a run an approval can release', () => {
        expect(dryRunBlocked(dryRun(null))).toBeNull();
        expect(dryRunBlocked(dryRun(undefined))).toBeNull();
    });

    it('says nothing before a dry run or for one that does not resolve', () => {
        expect(dryRunBlocked(null)).toBeNull();
        expect(dryRunBlocked({ valid: false, error: 'parse: no title' })).toBeNull();
    });

    it('says nothing for a dry run without an environment', () => {
        expect(dryRunBlocked({ ...dryRun(blocked), execution_context: null })).toBeNull();
    });
});
