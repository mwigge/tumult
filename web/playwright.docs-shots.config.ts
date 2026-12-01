import { defineConfig, devices } from '@playwright/test';

// The pictures of the docs, taken from mocked pages: those of
// docs/reference/ui-standard.md from the style snapshot, those of
// docs/guides/star-map-data.md, and those of the safe lake section of the
// README and the landing page. They are not tests: run them by hand after a
// change to how Krönika looks, and commit the pictures. SHOTS_OUT names
// another folder for them, to compare first. SHOTS_PORT moves the preview
// server off its default port.
const PORT = process.env.SHOTS_PORT ?? '4174';

export default defineConfig({
    testDir: './docs-shots',
    fullyParallel: false,
    workers: 1,
    reporter: 'list',
    use: { baseURL: `http://127.0.0.1:${PORT}` },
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
    webServer: {
        command: `npm run build && npm run preview -- --host 127.0.0.1 --port ${PORT}`,
        url: `http://127.0.0.1:${PORT}`,
        reuseExistingServer: false,
    },
});
