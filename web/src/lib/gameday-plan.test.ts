import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import {
    type GameDayPlan,
    hasSteadyState,
    listOf,
    PLAN_DEFAULTS,
    planProblems,
    planToon,
    rfc3339,
    stepPath,
    stepsOfLink,
} from './gameday-plan';

// The daemon's own test decodes this file as a GameDay
// (tumult-api/src/gameday_score.rs), so the text the form writes is one the
// daemon reads.
const FIXTURE = readFileSync(new URL('./gameday-plan.fixture.toon', import.meta.url), 'utf8');

const plan: GameDayPlan = {
    title: 'Q1 drill: "payments", queue & cache',
    description: 'Can checkout survive a queue outage?\nSecond line.',
    tags: 'gameday, payments, ',
    steps: [
        { registryId: 'reg-a', name: 'Queue loss: 30 s', complianceMaps: 'Art. 25, Art. 11' },
        { registryId: 'reg-b', name: 'Cache stampede', complianceMaps: '' },
        { registryId: 'reg-a', name: 'Queue loss: 30 s', complianceMaps: 'Art. 25' },
    ],
    passThreshold: 0.8,
    mttrTargetS: 45,
    recoveryRequired: true,
    day: {
        startsAt: '2026-12-17T09:00:00+01:00',
        durationMin: 120,
        location: 'Room 4, and the drill call',
        aim: 'gold',
        teams: 'runtime-team, data-team',
        roles: [
            { role: 'facilitator', who: 'Morgan' },
            { role: 'scribe', who: '' },
        ],
        agenda: [
            { atMin: 0, title: 'Briefing' },
            { atMin: 90, title: 'Debrief: "what" failed' },
            { atMin: 100, title: ' ' },
        ],
    },
};

const NO_DAY = {
    startsAt: '',
    durationMin: null,
    location: '',
    aim: '',
    teams: '',
    roles: [],
    agenda: [],
};

describe('the GameDay that the planning form writes', () => {
    it('is the TOON text that the daemon reads', () => {
        expect(planToon(plan)).toBe(FIXTURE);
    });

    it('leaves the plan out when nothing of the day is set', () => {
        expect(planToon({ ...plan, day: NO_DAY })).not.toContain('plan:');
    });

    it('writes the start of the day with its offset', () => {
        expect(rfc3339('2026-12-17T09:00', 60)).toBe('2026-12-17T09:00:00+01:00');
        expect(rfc3339('2026-07-01T18:30', -330)).toBe('2026-07-01T18:30:00-05:30');
        expect(rfc3339('', 60)).toBe('');
    });

    it('gives each step its own file, also when one experiment runs twice', () => {
        expect(stepPath(0, 'Queue loss: 30 s')).toBe('1-queue-loss-30-s.toon');
        expect(stepPath(2, 'Queue loss: 30 s')).toBe('3-queue-loss-30-s.toon');
        expect(stepPath(0, '!!!')).toBe('1-step.toon');
    });

    it('reads a comma separated list', () => {
        expect(listOf(' a, ,b ,')).toEqual(['a', 'b']);
    });

    it('says what is missing before it can be registered', () => {
        expect(planProblems(plan)).toEqual([]);
        expect(
            planProblems({ ...plan, title: ' ', steps: [], passThreshold: 2, mttrTargetS: 0 }),
        ).toEqual([
            'Give the GameDay a title.',
            'Pick at least one experiment.',
            'The pass threshold is a share from 0 to 1.',
            'The recovery target is a number of seconds above 0.',
        ]);
        expect(
            planProblems({
                ...plan,
                day: {
                    ...NO_DAY,
                    durationMin: 60,
                    agenda: [
                        { atMin: 30, title: 'Play' },
                        { atMin: 10, title: 'Briefing' },
                        { atMin: 60, title: 'Debrief' },
                    ],
                },
            }),
        ).toEqual([
            'The agenda item "Briefing" comes before the one above it.',
            'The agenda item "Debrief" is after the end of the day.',
        ]);
    });
});

describe('a link of a drafted GameDay', () => {
    it('gives its experiments in order and leaves out one that is not there', () => {
        const known = [
            { id: 'reg-a', name: 'Queue loss' },
            { id: 'reg-b', name: 'Cache stampede' },
        ];
        const steps = (query: string) =>
            stepsOfLink(new URLSearchParams(query), known).map((step) => step.registryId);
        expect(steps('experiments=reg-b,reg-x,reg-a')).toEqual(['reg-b', 'reg-a']);
        expect(steps('')).toEqual([]);
    });
});

describe('the recovery of a step', () => {
    it('is not asked of every step until a person asks for it', () => {
        expect(PLAN_DEFAULTS.recoveryRequired).toBe(false);
    });

    it('needs a steady state in the experiment', () => {
        expect(hasSteadyState('title: a\nsteady_state_hypothesis:\n  title: up\n')).toBe(true);
        expect(hasSteadyState('steady_state_hypothesis:  \r\n  title: up')).toBe(true);
        for (const without of [
            'title: a\nmethod[0]:\n',
            'steady_state_hypothesis: null\nmethod[0]:\n',
            'description: x\n  steady_state_hypothesis:\n',
        ])
            expect(hasSteadyState(without), without).toBe(false);
    });
});
