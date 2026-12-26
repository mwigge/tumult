import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
import type { ValidateToonResponse } from '../types';
import ToonEditor from './ToonEditor.svelte';

const taken = { valid: true as const, registry_id: 'reg-1', name: 'n', registered: true };

describe('the answer of the editor', () => {
    it('says what to write now in a file of an older form', () => {
        const reason = 'an old form that a later release will not read: line 3: x';
        const warnings = [{ rule: 'definition.old_form', reason }];
        const result = { ...taken, warnings };
        const said = render(ToonEditor, { props: { toon: 'title: n', result } }).body;
        expect(said).toContain('registered as');
        expect(said.replace(/\s+/g, ' ')).toContain(`The file is in ${reason}`);
    });

    it('has no note without a warning, also from an older daemon', () => {
        for (const result of [taken, { ...taken, warnings: [] }]) {
            const said = render(ToonEditor, { props: { toon: 'title: n', result } }).body;
            expect(said).toContain('registered as');
            expect(said).not.toContain('role="status"');
        }
    });
});

describe('a file the daemon refuses', () => {
    const shown = (result: ValidateToonResponse) =>
        render(ToonEditor, { props: { toon: 'title: n', result } }).body.replace(/\s+/g, ' ');

    it('has one line for each reason', () => {
        const said = shown({
            valid: false,
            error: "step 'a' uses x.\nstep 'b' uses y.",
            refusals: [
                { rule: 'tool.function_not_listed', reason: "step 'a' uses x." },
                { rule: 'tool.host_not_listed', reason: "step 'b' uses y." },
            ],
        });
        expect(said.match(/<li/g)).toHaveLength(2);
        expect(said).toContain("Step 'a' uses x.");
        expect(said).toContain('The file is not saved yet.');
        expect(said).not.toContain('This run would not start.');
        expect(said).not.toContain('Invalid experiment');
    });

    it('has its one reason when no rule is named, also from an older daemon', () => {
        const said = shown({ valid: false, error: 'validate: the experiment has no steps' });
        expect(said).toContain('validate: the experiment has no steps');
        expect(said).not.toContain('<li');
    });
});

describe('the file picker of the editor', () => {
    it('is there only where the page asks for a file', () => {
        const editor = (file?: boolean) =>
            render(ToonEditor, { props: { toon: '', result: null, file } }).body;
        expect(editor(true)).toContain('type="file"');
        expect(editor()).not.toContain('type="file"');
    });
});
