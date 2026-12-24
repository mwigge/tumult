import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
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
