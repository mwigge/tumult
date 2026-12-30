// Who declared a service, read from a real daemon: two sources declare the
// same service with other owners. The drawer of the Star Map names both and
// says that they differ, and one source stays when the other goes.
import { expect, test } from '@playwright/test';
import type { APIRequestContext } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

const file = (owner: string) =>
    `[[service]]\nname = "checkout"\ndepends_on = ["ledger"]\nowner = "${owner}"\n\n` +
    '[[service]]\nname = "ledger"\n';

let daemon: Daemon;

test.beforeAll(async () => {
    daemon = await startDaemon();
});

test.afterAll(() => {
    daemon?.stop();
});

async function declare(request: APIRequestContext, source: string, owner: string): Promise<void> {
    const sent = await request.post(`${daemon.base}/api/topology?source=${source}`, {
        data: file(owner),
        headers: { 'content-type': 'application/toml' },
    });
    expect(sent.status(), await sent.text()).toBe(200);
}

test('the drawer names each source of a service, and what is left when one goes', async ({
    page,
    request,
}, info) => {
    await declare(request, 'file', 'team-core');
    await declare(request, 'team-shop', 'team-shop');

    await page.goto(`${daemon.base}/starmap?sel=svc%3Acheckout`);
    const drawer = page.getByTestId('starmap-drawer');
    const time = /\d{4}-\d\d-\d\d \d\d:\d\d UTC/.source;
    await expect(drawer.getByRole('heading', { name: 'Declared by' })).toBeVisible();
    const sources = drawer.getByRole('listitem').filter({ hasText: 'imported' });
    await expect(sources).toHaveText([
        new RegExp(`^file, imported ${time}: owner team-core$`),
        new RegExp(`^team-shop, imported ${time}: owner team-shop$`),
    ]);
    await expect(drawer).toContainText('Check: two sources name another owner or tier');
    await drawer.screenshot({ path: info.outputPath('two-sources.png') });

    const gone = await request.delete(`${daemon.base}/api/topology/sources/file`);
    expect(gone.status(), await gone.text()).toBe(200);
    await page.reload();
    await expect(sources).toHaveText([/^team-shop, imported .*: owner team-shop$/]);
    await expect(drawer).not.toContainText('two sources name');
});
