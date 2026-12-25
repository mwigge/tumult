import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { Span } from '../types';
import Waterfall from './Waterfall.svelte';

const span = (id: string, span_name: string, span_attrs: Record<string, string>) =>
    ({
        span_id: id,
        parent_span_id: null,
        span_name,
        span_attrs,
        ts_ns: 1,
        duration_ns: 1,
        status_code: 'Ok',
    }) as unknown as Span;

const shown = (one: Span) =>
    render(Waterfall, { props: { spans: [one], onselect: () => {} } }).body.replace(
        /<!--.*?-->/g,
        '',
    );

describe('the name of a row', () => {
    it('is the step it shows, after what kind of span it is', () => {
        const html = shown(span('a', 'resilience.probe', { 'resilience.action.name': 'is-up' }));
        expect(html).toMatch(/<em[^>]*>probe<\/em>\s+is-up/);
        expect(html).toContain('title="probe is-up');
    });

    it('is the script that a script span starts, without its folder', () => {
        const attrs = { 'script.path': '/run/tumult-rehearsal/actions/move-file.sh' };
        const html = shown(span('a', 'script.execute', attrs));
        expect(html).toMatch(/<em[^>]*>execute<\/em>\s+move-file</);
        expect(html).not.toContain('/run/');
    });

    it('is the name of the span when it is of no step', () => {
        const html = shown(span('a', 'resilience.experiment', {}));
        expect(html).toMatch(/<em[^>]*>experiment<\/em>\s*<\/span>/);
        expect(html).toContain('title="resilience.experiment');
    });
});
