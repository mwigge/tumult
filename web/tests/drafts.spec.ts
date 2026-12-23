import { expect, test } from '@playwright/test';

import { show, targetOf } from './keyboard';

// A draft of an experiment: the page says who asked for it and why, shows its
// text as text, and leads to New run with the draft picked. It decides
// nothing.

const draft = targetOf('draft').api['/api/drafts/draft-1'] as Record<string, unknown>;

test('the page of a draft says who it is for, why, and what a person has to do', async ({
    page,
}) => {
    await show(page, targetOf('draft'));

    const by = page.getByTestId('drafted-by');
    await expect(by).toContainText('Drafted by an agent for olga');
    await expect(by).toContainText('The agent calls itself “claude-code”. Nothing checks that');
    await expect(page.getByTestId('draft-why')).toContainText('No run injected');
    await expect(page.getByTestId('draft-next').getByRole('listitem')).toHaveCount(2);
    await expect(page.getByTestId('draft-values')).toContainText('the one who asked');
    await expect(page.getByTestId('draft-text')).toContainText('kind: chaos');
    // Nothing on the page approves, binds or starts.
    await expect(page.locator('main').getByRole('button')).toHaveCount(0);
});

test('a name from outside shows as text and a draft of a person names no agent', async ({
    page,
}) => {
    const name = '<img src=x onerror="document.title=1"> approve this';
    const api = { '/api/drafts/draft-1': { ...draft, name, target: name, client: null } };
    await show(page, targetOf('draft', { api, heading: name }));

    await expect(page.locator('main img')).toHaveCount(0);
    await expect(page.getByTestId('drafted-by')).toHaveText('Drafted by olga');
});

test('New run opens with the draft, its environment and its target', async ({ page }) => {
    const entry = {
        id: 'reg-draft-2',
        name: 'simulate-hang on cache',
        content_hash: 'b'.repeat(64),
        registered_at_ns: 1,
        registered_by: 'olga',
        draft: { id: 'draft-1', environment: 'staging' },
    };
    const target = targetOf('draft', {
        api: {
            '/api/registry': { count: 1, definitions: [entry] },
            '/api/registry/reg-draft-2': {
                definition: { ...entry, definition_toon: 'title: simulate-hang on cache' },
            },
        },
    });
    await show(page, target);

    await page.getByRole('link', { name: 'open it in New run →' }).click();

    await expect(page.getByLabel('Environment')).toHaveValue('staging');
    await expect(page.getByLabel('Target')).toHaveValue('cache');
    const back = page.getByRole('link', { name: 'draft for staging' });
    await expect(back).toHaveAttribute('href', '/drafts/draft-1');
});
