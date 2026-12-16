#!/usr/bin/env node
// Take the docs screenshots of Krönika, one picture per entry of shots.json.
// shoot.sh runs this after data.py. See README.md next to this file.
//
// Usage: node scripts/docs-shots/shoot.mjs <work dir> <out dir> [name ...]
//
// <work dir> holds stack.json (url and admin password of the docs daemon,
// and labs_url, the labs shell, for an entry of the labs), ids.json (the ids
// data.py found) and report.html. With names, only those entries are taken.
//
// An entry of shots.json:
//   name    the file name, without .png
//   route   the page to open; {key} is replaced by the value of key in
//           ids.json
//   base    labs: the route is a page of the labs shell at labs_url, not
//           of Krönika
//   demo    true: the picture needs the demo stack of make demo, with its
//           labs and the runs of their lessons. Without labs_url in
//           stack.json, as shoot.sh writes it, the entry is skipped
//   file    instead of route: a file of the work dir, opened without
//           signing in (the HTML report)
//   login   false: open the page signed out
//   height  the viewport height in CSS pixels (default 900; width is 1440)
//   theme   dark: the page loads with the dark theme saved, as a user who
//           picked it (default light)
//   steps   what to do before the picture, in order; each step is one of
//           click, fill [selector, text], scrollTo (with offset), blur,
//           reload, waitFor (a selector that must show) and wait (ms)
//
// Every picture is 1440 CSS pixels wide at device scale 2, in the light
// theme unless the entry names another, en-GB and Europe/Stockholm. A PNG
// with any chunk other than IHDR, IDAT and IEND fails the run, so no picture
// carries metadata.

import { readFileSync, mkdirSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, '..', '..');
const PLAYWRIGHT = join(ROOT, 'web', 'node_modules', 'playwright', 'index.mjs');
const WIDTH = 1440;
const SETTLE_MS = 1800;
const PNG_CHUNKS = new Set(['IHDR', 'IDAT', 'IEND']);

const [work, out, ...only] = process.argv.slice(2);
if (!work || !out) {
  process.stderr.write('usage: node shoot.mjs <work dir> <out dir> [name ...]\n');
  process.exit(2);
}
const stack = JSON.parse(readFileSync(join(work, 'stack.json'), 'utf8'));
const ids = JSON.parse(readFileSync(join(work, 'ids.json'), 'utf8'));
const shots = JSON.parse(readFileSync(join(HERE, 'shots.json'), 'utf8'));
const unknown = only.filter((name) => !shots.some((shot) => shot.name === name));
if (unknown.length) throw new Error(`not in shots.json: ${unknown.join(', ')}`);

// `{key}` in a route or a step, from ids.json.
function fill(text) {
  return text.replace(/\{([a-z.]+)\}/g, (_, key) => {
    if (!(key in ids)) throw new Error(`no id ${key} in ids.json`);
    return encodeURIComponent(ids[key]);
  });
}

// The chunk types of a PNG file, in order.
function pngChunks(file) {
  const bytes = readFileSync(file);
  const types = [];
  for (let at = 8; at < bytes.length; ) {
    const length = bytes.readUInt32BE(at);
    types.push(bytes.toString('latin1', at + 4, at + 8));
    at += 12 + length;
  }
  return types;
}

async function settle(page) {
  await page.waitForLoadState('networkidle').catch(() => {});
  // The ECharts canvases draw after the data arrives.
  await page.waitForTimeout(SETTLE_MS);
  await page.waitForLoadState('networkidle').catch(() => {});
}

async function step(page, s) {
  if (s.click) await page.locator(fill(s.click)).first().click();
  if (s.fill) await page.locator(s.fill[0]).first().fill(fill(s.fill[1]));
  if (s.reload) await page.reload();
  if (s.waitFor) await page.locator(s.waitFor).first().waitFor({ timeout: 120000 });
  if (s.scrollTo) {
    await page
      .locator(s.scrollTo)
      .first()
      .evaluate(
        (el, offset) => window.scrollTo(0, el.getBoundingClientRect().top + window.scrollY - offset),
        s.offset ?? 16,
      );
  }
  if (s.blur) {
    await page.evaluate(() => {
      const active = document.activeElement;
      if (active && active !== document.body) active.blur();
    });
  }
  if (s.wait) await page.waitForTimeout(s.wait);
  await settle(page);
}

// The bootstrap admin sets a new password at the first sign in. Each later
// sign in uses the new one.
let adminPassword = stack.admin_password;

async function signIn(page) {
  await page.goto(`${stack.url}/login`);
  await page.fill('input[autocomplete=username]', 'admin');
  if (adminPassword === stack.admin_password) {
    await page.fill('input[autocomplete=current-password]', adminPassword);
    await page.click('button[type=submit]');
    adminPassword = `${stack.admin_password}-changed`;
    await page.fill('input[autocomplete=new-password] >> nth=0', adminPassword);
    await page.fill('input[autocomplete=new-password] >> nth=1', adminPassword);
    await page.click('button[type=submit]');
    await page.getByRole('status').waitFor();
    await page.fill('input[autocomplete=username]', 'admin');
  }
  await page.fill('input[autocomplete=current-password]', adminPassword);
  await Promise.all([
    page.waitForURL((url) => !url.pathname.startsWith('/login')),
    page.click('button[type=submit]'),
  ]);
}

// Where the route of a shot is: Krönika, or the labs shell for base labs.
function base(shot) {
  if (shot.base === undefined) return stack.url;
  if (shot.base !== 'labs') throw new Error(`${shot.name}: unknown base ${shot.base}`);
  if (!stack.labs_url) throw new Error(`${shot.name}: stack.json has no labs_url`);
  return stack.labs_url;
}

async function take(page, shot) {
  await page.setViewportSize({ width: WIDTH, height: shot.height ?? 900 });
  const url = shot.file
    ? pathToFileURL(resolve(work, shot.file)).href
    : `${base(shot)}${fill(shot.route)}`;
  await page.goto(url);
  await settle(page);
  for (const s of shot.steps ?? []) await step(page, s);
  const kronika = !shot.file && shot.base === undefined;
  if (shot.login !== false && kronika && new URL(page.url()).pathname === '/login') {
    throw new Error(`${shot.name}: the page sent us to the login`);
  }
  const file = join(out, `${shot.name}.png`);
  await page.screenshot({ path: file, type: 'png' });
  const chunks = new Set(pngChunks(file));
  const extra = [...chunks].filter((type) => !PNG_CHUNKS.has(type));
  if (extra.length) throw new Error(`${shot.name}: the PNG holds ${extra.join(', ')}`);
  process.stdout.write(`   shot: ${shot.name} ${statSync(file).size} bytes\n`);
}

const { chromium } = await import(pathToFileURL(PLAYWRIGHT).href);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();

// One signed out and one signed in page per theme, made when a shot needs
// it. The theme is saved before any script of the page runs, the way the
// theme button of Krönika saves it, so the page loads in that theme.
async function pages(theme) {
  const context = () =>
    browser.newContext({
      viewport: { width: WIDTH, height: 900 },
      deviceScaleFactor: 2,
      colorScheme: theme,
      locale: 'en-GB',
      timezoneId: 'Europe/Stockholm',
    });
  const outside = await context();
  const inside = await context();
  for (const ctx of [outside, inside]) {
    // The docs daemon, the labs shell and local files only: a page that
    // asks for more gets nothing, so a picture never depends on the network.
    const allowed = [stack.url, stack.labs_url].filter(Boolean);
    await ctx.route('**/*', (route) => {
      const url = route.request().url();
      const local =
        allowed.some((prefix) => url.startsWith(prefix)) || /^(file|data|blob):/.test(url);
      return local ? route.continue() : route.abort();
    });
    await ctx.addInitScript((saved) => {
      try {
        localStorage.setItem('tumult.theme', saved);
      } catch {
        // file:// pages have no storage; the report follows colorScheme.
      }
    }, theme);
  }
  const signedOut = await outside.newPage();
  const page = await inside.newPage();
  for (const p of [signedOut, page]) {
    p.on('pageerror', (error) => process.stderr.write(`pageerror: ${error.message}\n`));
  }
  await signIn(page);
  return { signedOut, page };
}

try {
  const themes = new Map();
  for (const shot of shots) {
    if (only.length && !only.includes(shot.name)) continue;
    if (shot.demo && !stack.labs_url && !only.length) {
      process.stdout.write(`   skip: ${shot.name} needs the demo stack\n`);
      continue;
    }
    const theme = shot.theme ?? 'light';
    if (!themes.has(theme)) themes.set(theme, await pages(theme));
    const { signedOut, page } = themes.get(theme);
    const signed = shot.login !== false && !shot.file;
    await take(signed ? page : signedOut, shot);
  }
} finally {
  await browser.close();
}
