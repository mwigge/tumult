import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
import PlanNotes from './PlanNotes.svelte';

const line = (name: string) => `step '${name}' runs under an allow_steps entry`;

describe('the notes of a plan', () => {
    it('counts the steps the operator allowed, of a plan and of a run', () => {
        const one = render(PlanNotes, { props: { operatorSteps: [line('a')] } }).body;
        const text = one.replace(/\s+/g, ' ');
        expect(text).toContain(
            '1 step of this plan runs only because an admin allowed it in the tool policy.',
        );
        const two = render(PlanNotes, {
            props: { operatorSteps: [line('a'), line('b')], ended: true },
        }).body.replace(/\s+/g, ' ');
        expect(two).toContain(
            '2 steps of this run ran only because an admin allowed them in the tool policy.',
        );
        expect(two).toContain(line('b'));
    });

    it('says what a fault lacks, and that a person may still ask', () => {
        const warnings = [{ rule: 'agent.guard', reason: 'a fault needs a guard' }];
        const said = render(PlanNotes, { props: { warnings } }).body;
        expect(said).toContain('agent.guard');
        expect(said).toContain('a fault needs a guard');
        expect(said).toContain('You may ask for this run. An AI agent may not');
        expect(said).not.toContain('tool policy');
    });

    it('says what to write in a file of an old form, and not that a fault lacks it', () => {
        const reason = 'an old form that a later release will not read: line 3: x';
        const warnings = [{ rule: 'definition.old_form', reason }];
        const said = render(PlanNotes, { props: { warnings } }).body.replace(/\s+/g, ' ');
        expect(said).toContain(`The file is in ${reason}`);
        expect(said).not.toContain('A fault of this plan lacks');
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
