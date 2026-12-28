// A connected SigNoz, on a real daemon and lake: a small server here gives
// the answers of SigNoz, the daemon reads them, and the page Alerts and the
// Star Map show what came with its source. No test reaches a real SigNoz.
import { mkdtempSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

import { startDaemon } from './daemon';
import type { Daemon } from './daemon';

const KEY = 'k3y-that-nobody-may-see';

const ANSWERS: Record<string, unknown> = {
    '/api/v2/services': {
        status: 'success',
        data: [
            { serviceName: 'shop', callRate: 1.5, errorRate: 25, p99: 134_904_709.2 },
            { serviceName: 'mail', callRate: 0.2, errorRate: 0, p99: 2_000_000.5 },
        ],
    },
    '/api/v1/dependency_graph': [{ parent: 'shop', child: 'mail', callRate: 0.2, errorRate: 0 }],
    '/api/v1/alerts': {
        status: 'success',
        data: [
            {
                labels: { alertname: 'Shop is slow', 'service.name': 'shop', severity: 'warning' },
                annotations: { summary: 'p99 over 1 s' },
                startsAt: '2026-12-28T04:54:56.389435143Z',
                fingerprint: '20a6f812049aa3ef',
            },
        ],
    },
};

let signoz: Server;
let daemon: Daemon;

test.beforeAll(async () => {
    signoz = createServer((request, response) => {
        const known = request.headers['signoz-api-key'] === KEY;
        const answer = known ? ANSWERS[request.url ?? ''] : undefined;
        response.writeHead(answer === undefined ? 401 : 200, {
            'content-type': 'application/json',
        });
        response.end(JSON.stringify(answer ?? { status: 'error' }));
    });
    await new Promise<void>((ready) => signoz.listen(0, '127.0.0.1', ready));
    const { port } = signoz.address() as AddressInfo;
    const folder = mkdtempSync(join(tmpdir(), 'tumult-connect-'));
    const [key, file] = [join(folder, 'key'), join(folder, 'connectors.toml')];
    writeFileSync(key, KEY, { mode: 0o600 });
    const lines = [
        '[[connector]]',
        'name = "signoz-team"',
        'kind = "signoz"',
        `url = "http://127.0.0.1:${port}"`,
        'private_address = true',
        'environment = "staging"',
        `key_file = "${key}"`,
        'read = ["services", "calls", "alerts"]',
    ];
    writeFileSync(file, `${lines.join('\n')}\n`, { mode: 0o600 });
    daemon = await startDaemon(undefined, { TUMULT_CONNECTORS_FILE: file });
});

test.afterAll(() => {
    daemon?.stop();
    signoz?.close();
});

test('the page Alerts shows the connector and the alert that it found', async ({ page }, info) => {
    const line = page.getByTestId('connector');
    await expect(async () => {
        await page.goto(`${daemon.base}/alerts?range=90d`);
        await expect(line).toContainText('up', { timeout: 2_000 });
    }).toPass();
    await expect(line).toContainText('signoz-team');
    await expect(line).toContainText('SigNoz, staging: services, calls, alerts; last good read');
    const alert = page.getByRole('row', { name: /Shop is slow/ });
    for (const text of ['open', 'warning', 'shop', 'staging', 'SigNoz'])
        await expect(alert).toContainText(text);
    await page.screenshot({ path: info.outputPath('alerts-connector.png') });
});

test('the Star Map says who saw a service, and when', async ({ page }, info) => {
    await page.goto(`${daemon.base}/starmap?sel=svc%3Ashop`);
    const drawer = page.getByTestId('starmap-drawer');
    await expect(drawer.getByRole('heading', { name: 'Seen by' })).toBeVisible();
    await expect(drawer.getByRole('listitem').filter({ hasText: 'last seen' })).toHaveText(
        /^signoz-team, last seen .* ago, first .* ago: 1\.5 calls\/s, 25\.00 % errors, p99 135ms$/,
    );
    await expect(drawer).not.toContainText('Declared by');
    await drawer.screenshot({ path: info.outputPath('seen-by.png') });
});
