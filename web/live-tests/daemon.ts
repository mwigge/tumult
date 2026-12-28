// A real daemon for the tests of Krönika: `tumultd` with a home and a lake
// of its own, on ports of the loopback that are free.
import { spawn, spawnSync } from 'node:child_process';
import { lstatSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect } from '@playwright/test';

export interface Daemon {
    /** The home of the daemon: its working directory and its lake. */
    home: string;
    /** Where the daemon serves the pages and the API. */
    base: string;
    /** The environment of a binary: this home, and nothing of the machine but its PATH. */
    env(more?: Record<string, string>): Record<string, string>;
    stop(): void;
}

export function binary(name: 'TUMULT_BIN' | 'TUMULTD_BIN'): string {
    const path = process.env[name];
    if (!path) throw new Error(`${name} must name the binary this test runs`);
    return path;
}

// A port of the loopback that is free now.
function freePort(): Promise<number> {
    return new Promise((resolve, reject) => {
        const server = createServer();
        server.once('error', reject);
        server.listen(0, '127.0.0.1', () => {
            const address = server.address();
            const port = typeof address === 'object' && address !== null ? address.port : 0;
            server.close(() => resolve(port));
        });
    });
}

/** The system tool policy file. Beside it, the file this daemon names
    would not rule, so the daemon would not start. */
const SYSTEM_POLICY = '/etc/tumult/tools.toon';

/** Stop at once, in one line, on a machine with a system tool policy file. */
function refuseASystemPolicy(): void {
    try {
        lstatSync(SYSTEM_POLICY);
    } catch {
        return;
    }
    throw new Error(
        `this machine has a system tool policy file (${SYSTEM_POLICY}): the live tests name their own file, so they run only on a machine without one`,
    );
}

/** Start `tumultd` in a new home and wait until it answers. `org` is the
    org file of the house, next to the lake, when the test needs one.
    `settings` are more settings of the daemon. */
export async function startDaemon(
    org?: string,
    settings: Record<string, string> = {},
): Promise<Daemon> {
    refuseASystemPolicy();
    const home = mkdtempSync(join(tmpdir(), 'tumult-live-'));
    if (org) writeFileSync(join(home, 'org.yaml'), org);
    // The tool policy file the operator names is there before the daemon
    // starts; allowSteps adds the entries.
    mkdirSync(join(home, '.tumult'), { mode: 0o755 });
    writeFileSync(join(home, '.tumult', 'tools.toon'), '', { mode: 0o600 });
    const env = (more: Record<string, string> = {}) => ({
        PATH: process.env.PATH ?? '',
        HOME: home,
        ...more,
    });
    const [grpc, http] = [await freePort(), await freePort()];
    const base = `http://127.0.0.1:${http}`;
    const child = spawn(binary('TUMULTD_BIN'), [], {
        cwd: home,
        env: env({
            TUMULT_LAKE_PATH: join(home, 'lake.duckdb'),
            // The operator names the tool policy of the home; allowSteps writes it.
            TUMULT_TOOL_POLICY: join(home, '.tumult', 'tools.toon'),
            KRONIKA_OTLP_GRPC_ADDR: `127.0.0.1:${grpc}`,
            KRONIKA_OTLP_HTTP_ADDR: `127.0.0.1:${http}`,
            ...settings,
        }),
        stdio: ['ignore', 'pipe', 'pipe'],
    });
    let log = '';
    child.stdout?.on('data', (chunk) => (log += String(chunk)));
    child.stderr?.on('data', (chunk) => (log += String(chunk)));
    await expect
        .poll(
            async () => {
                if (child.exitCode !== null) throw new Error(`tumultd ended:\n${log}`);
                const answer = await fetch(`${base}/api/me`).catch(() => null);
                return answer?.status ?? 0;
            },
            { message: 'the daemon answers', timeout: 60_000 },
        )
        .toBe(200);
    return { home, base, env, stop: () => void child.kill('SIGTERM') };
}

/** Stop `daemon`, and start one with `settings` on its lake once it let go of
    it. The home stays the one of the first daemon. */
export async function startAgain(
    daemon: Daemon,
    settings: Record<string, string> = {},
): Promise<Daemon> {
    const lake = { TUMULT_LAKE_PATH: join(daemon.home, 'lake.duckdb') };
    daemon.stop();
    let next: Daemon | undefined;
    await expect(async () => {
        next = { ...(await startDaemon(undefined, { ...lake, ...settings })), home: daemon.home };
    }).toPass({ timeout: 60_000 });
    if (!next) throw new Error('the daemon did not start again');
    return next;
}

/** Allow the named process steps of `file` in the home, as its admin does:
    `tumult tools allow-step` writes the exact entry of each step to the tool
    policy of the home. The CLI and the daemon both run under that file. */
export function allowSteps(daemon: Daemon, file: string, activities: string[]): void {
    for (const activity of activities) {
        const done = spawnSync(binary('TUMULT_BIN'), ['tools', 'allow-step', file, activity], {
            cwd: daemon.home,
            env: daemon.env(),
            encoding: 'utf8',
        });
        expect(done.status, done.stderr).toBe(0);
    }
}
