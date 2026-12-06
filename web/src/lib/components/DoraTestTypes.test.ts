import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';

import type { DoraTestTypeCount, DoraTestTypes } from '../types';
import DoraTestTypesView from './DoraTestTypes.svelte';
import { badge, rowOf, textOf } from './dr-test-data';

const none = (id: string): DoraTestTypeCount => ({
    id,
    runs: 0,
    records: 0,
    count: 0,
    source: 'none',
});

const block = (over: Partial<DoraTestTypes> = {}): DoraTestTypes => ({
    row: 'dora.art25.1',
    cite: 'Art. 25(1)',
    source_url: 'https://eur-lex.europa.eu/eli/reg/2022/2554/oj',
    window_days: 365,
    note: 'This view shows which test types of Art. 25(1) hold Tumult evidence. It is not a score.',
    catalogue: [
        {
            id: 'open_source_analysis',
            title: 'Open source analyses',
            run_kinds: [],
            exercise_types: [],
            evidenced_by: 'left to other tools',
        },
        {
            id: 'scenario_based',
            title: 'Scenario-based tests',
            run_kinds: ['chaos', 'dr'],
            exercise_types: ['failover', 'gameday'],
            evidenced_by: 'chaos and dr runs; failover and gameday records',
        },
        {
            id: 'performance',
            title: 'Performance testing',
            run_kinds: ['performance', 'robustness'],
            exercise_types: [],
            evidenced_by: 'performance and robustness runs',
        },
        {
            id: 'penetration',
            title: 'Penetration testing',
            run_kinds: [],
            exercise_types: ['pentest', 'tlpt'],
            evidenced_by: 'pentest and tlpt records',
        },
    ],
    entity: [
        none('open_source_analysis'),
        { id: 'scenario_based', runs: 3, records: 1, count: 4, source: 'runs and records' },
        { id: 'performance', runs: 2, records: 0, count: 2, source: 'runs' },
        { id: 'penetration', runs: 0, records: 1, count: 1, source: 'records' },
    ],
    functions: [],
    ...over,
});

const html = (types: DoraTestTypes) => render(DoraTestTypesView, { props: { types } }).body;

describe('the Art. 25(1) test types of the DORA view', () => {
    it('is a table of every type with its count and its source', () => {
        const page = html(block());
        expect(page).toContain('<caption');
        expect(textOf(page)).toContain('Art. 25(1) test types');
        const scenario = rowOf(page, 'data-test-type="scenario_based"');
        expect(textOf(scenario)).toContain(
            'Scenario-based tests chaos and dr runs; failover and gameday records 4',
        );
        expect(scenario).toMatch(badge('ok', 'runs and records'));
        expect(rowOf(page, 'data-test-type="performance"')).toMatch(badge('ok', 'runs'));
        expect(rowOf(page, 'data-test-type="penetration"')).toMatch(badge('ok', 'records'));
    });

    it('says none for a type with no evidence and names the type left to other tools', () => {
        const open = rowOf(html(block()), 'data-test-type="open_source_analysis"');
        expect(open).toMatch(badge('neutral', 'none'));
        expect(textOf(open)).toContain('Open source analyses left to other tools 0');
    });

    it('counts the types with evidence, names the window and says it is no score', () => {
        const text = textOf(html(block()));
        expect(text).toContain('3 of 4 types hold evidence in the last 365 days');
        expect(text).toContain('It is not a score.');
        expect(html(block())).toContain('href="https://eur-lex.europa.eu/eli/reg/2022/2554/oj"');
    });

    it('shows a type the daemon sent no count for as none', () => {
        const page = html(block({ entity: [] }));
        expect(rowOf(page, 'data-test-type="performance"')).toMatch(badge('neutral', 'none'));
        expect(textOf(page)).toContain('0 of 4 types hold evidence');
    });
});
