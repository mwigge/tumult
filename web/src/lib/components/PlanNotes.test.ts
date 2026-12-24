import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
import PlanNotes from './PlanNotes.svelte';

const line = (name: string) => `step '${name}' runs under an allow_steps entry`;

describe('the notes of a plan', () => {
    it('counts the steps the operator allowed, of a plan and of a run', () => {
        const one = render(PlanNotes, { props: { operatorSteps: [line('a')] } }).body;
        const text = one.replace(/\s+/g, ' ');
        expect(text).toContain('1 step of this plan is no tool');
        const two = render(PlanNotes, {
            props: { operatorSteps: [line('a'), line('b')], ended: true },
        }).body.replace(/\s+/g, ' ');
        expect(two).toContain('2 steps of this run are no tool');
        expect(two).toContain(line('b'));
    });

    it('says what a fault lacks, and that a person may still ask', () => {
        const warnings = [{ rule: 'agent.guard', reason: 'a fault needs a guard' }];
        const said = render(PlanNotes, { props: { warnings } }).body;
        expect(said).toContain('agent.guard');
        expect(said).toContain('a fault needs a guard');
        expect(said).toContain('You may ask for this run. An AI agent may not');
        expect(said).not.toContain('no tool');
    });

    it('says why the steps are not known, and lists none', () => {
        const plan = render(PlanNotes, { props: { unknown: 'plan' } }).body;
        expect(plan).toContain('The plan could not be read');
        const run = render(PlanNotes, { props: { operatorSteps: [line('a')], unknown: 'run' } });
        expect(run.body).toContain('keeps no record');
        expect(run.body).not.toContain(line('a'));
    });

    it('says nothing of a plan with neither', () => {
        expect(render(PlanNotes, { props: {} }).body).not.toContain('role="status"');
    });
});
