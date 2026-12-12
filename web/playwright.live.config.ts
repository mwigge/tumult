import { defineConfig, devices } from '@playwright/test';

// The tests of Krönika against a real daemon. They start `tumultd`, which
// serves the pages and the API, and fill its lake with a real run, so they
// need the two binaries: TUMULTD_BIN and TUMULT_BIN name them.
export default defineConfig({
    testDir: './live-tests',
    fullyParallel: false,
    forbidOnly: Boolean(process.env.CI),
    retries: process.env.CI ? 1 : 0,
    workers: 1,
    reporter: 'list',
    // A page asks the daemon for its view several times at once, and a debug
    // build takes seconds for each answer: more than the default wait of 5 s.
    expect: { timeout: 30_000 },
    use: { trace: 'retain-on-failure' },
    projects: [
        {
            name: 'chromium',
            use: {
                ...devices['Desktop Chrome'],
                launchOptions: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
                    ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
                    : {},
            },
        },
    ],
});
