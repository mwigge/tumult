#!/usr/bin/env node
// Take the docs pictures of Krönika and the labs shell, one per entry of
// shots.json with `by` page or terminal. shoot.sh runs this once the data is
// there. See README.md next to this file.
//
// Usage: node scripts/docs-shots/shoot.mjs <work dir> <out dir> [name ...]
//
// <work dir> holds stack.json (url, token, labs_url), ids.json (the ids
// data.py found) and the pages data.py and cast.py saved. With names, only
// those entries are taken, with the entries they come `after`.
//
// An entry of shots.json that this script takes:
//   name    the file name, without .png
//   route   the page to open; {key} is replaced by the value of key in
//           ids.json
//   base    labs: the route is a page of the labs shell at labs_url
//   file    instead of route: a file of the work dir, opened without
//           signing in (a report, or a terminal page of cast.py)
//   after   instead of route: go on from the page of that entry, as it is
//   user    who is signed in (default admin); none: signed out
//   height  the viewport height in CSS pixels (default 900; width is 1440)
//   theme   dark (default light)
//   steps   what to do before the picture, in order; see step() below
//   shows   selectors that must show on the picture; the first one tells a
//           reader what the picture is about
//   crop    take this element only, with 12 pixels around it, or
//           `pad` pixels
//   may     the states the picture may show: empty, error, loading
//
// Every picture is 1440 CSS pixels wide at device scale 2, in the light
// theme unless the entry names another, en-GB and Europe/Stockholm, with no
// animation. A picture that fails is saved as <name>.failed.png, the others
// go on, and the script exits 1. A picture fails when it does not show what
// `shows` says, when it shows a sign in, an error, a loading or an empty
// state that `may` does not allow, when its text holds a secret, an email
// address or a path of this machine, and when the PNG has metadata.

import { readFileSync, mkdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { hostname, userInfo } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, '..', '..');
const PLAYWRIGHT = join(ROOT, 'web', 'node_modules', 'playwright', 'index.mjs');
const WIDTH = 1440;
// How much of the page a cropped picture shows around its element.
const PAD = 12;
const SETTLE_MS = Number(process.env.DOCS_SHOTS_SETTLE_MS ?? 1800);
// A step waits this long, unless it names its own time.
const STEP_MS = Number(process.env.DOCS_SHOTS_STEP_MS ?? 30000);
const PNG_CHUNKS = new Set(['IHDR', 'IDAT', 'IEND']);
// What each state of State.svelte looks like on the page.
const STATES = {
  error: '.state.error',
  loading: '.skeleton, .state[aria-busy=true]',
  empty: '.state:not(.error):not([aria-busy=true])',
};

const [work, out, ...only] = process.argv.slice(2);
if (!work || !out) {
  process.stderr.write('usage: node shoot.mjs <work dir> <out dir> [name ...]\n');
  process.exit(2);
}
const read = (file, none) => {
  try {
    return JSON.parse(readFileSync(file, 'utf8'));
  } catch (error) {
    if (none !== undefined && error.code === 'ENOENT') return none;
    throw error;
  }
};
const stack = read(join(work, 'stack.json'));
const ids = read(join(work, 'ids.json'), {});
// A terminal picture is the page that cast.py made of its commands.
const terminal = (shot) => ({ name: shot.name, file: `terminal/${shot.name}.html`, crop: '.terminal', pad: 0 });
const shots = read(join(HERE, 'shots.json'))
  .shots.filter((shot) => ['page', 'terminal'].includes(shot.by ?? 'page'))
  .map((shot) => (shot.by === 'terminal' ? terminal(shot) : shot));
const byName = new Map(shots.map((shot) => [shot.name, shot]));
const unknown = only.filter((name) => !byName.has(name));
if (unknown.length) throw new Error(`not taken by shoot.mjs: ${unknown.join(', ')}`);

// The text a picture may not hold: the patterns of private.json, and the
// secrets of this stack and the names of this machine by value.
const PRIVATE = read(join(HERE, 'private.json')).map(
  ({ name, pattern }) => [name, new RegExp(pattern)],
);
const SECRETS = new Set(
  Object.entries(stack)
    .filter(([key, value]) => /password|token|secret/.test(key) && value)
    .map(([, value]) => value),
);

function privateText(text) {
  for (const [name, pattern] of PRIVATE) {
    if (pattern.test(text)) return name;
  }
  for (const secret of SECRETS) {
    if (text.includes(secret)) return 'a secret of the stack';
  }
  const words = new Set(text.split(/[^\w.-]+/));
  if (words.has(hostname())) return 'the name of this machine';
  if (words.has(userInfo().username)) return 'the user of this machine';
  return null;
}

// `{key}` in a route or a step, from ids.json: as an address takes it, or
// `as` it is typed.
function fill(text, as = encodeURIComponent) {
  return text.replace(/\{([a-z._-]+)\}/g, (_, key) => {
    if (!(key in ids)) throw new Error(`no id ${key} in ids.json`);
    return as(ids[key]);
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
  await page.waitForLoadState('networkidle', { timeout: 5000 }).catch(() => {});
  // The ECharts canvases draw after the data arrives.
  await page.waitForTimeout(SETTLE_MS);
}

// Ask the API of Krönika with the token of admin.
async function ask(method, path, body) {
  const answer = await fetch(`${stack.url}${path}`, {
    method,
    headers: { authorization: `Bearer ${stack.token}`, 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!answer.ok) throw new Error(`${method} ${path}: HTTP ${answer.status} ${await answer.text()}`);
  const text = await answer.text();
  return text ? JSON.parse(text) : {};
}

// Approve the run that a link of the page names, as admin, for exactly the
// plan and the tools of its request.
async function approve(page, selector) {
  const href = await page.locator(selector).first().getAttribute('href');
  const path = `/api/runs/${new URL(href, page.url()).pathname.split('/').pop()}`;
  const { request } = (await ask('GET', path)).approval;
  await ask('POST', `${path}/approve`, {
    pin: request.pin_hash,
    binding: request.binding,
    note: 'read the plan and its target',
  });
}

// One step: each key does one thing, in the order of this function.
async function step(page, s) {
  const timeout = s.timeout ?? STEP_MS;
  const at = (selector) => page.locator(fill(selector)).first();
  if (s.click) await at(s.click).click({ timeout });
  if (s.check) await at(s.check).check({ timeout });
  if (s.fill) await at(s.fill[0]).fill(fill(s.fill[1], String), { timeout });
  if (s.select) await at(s.select[0]).selectOption(fill(s.select[1]), { timeout });
  if (s.approve) await approve(page, s.approve);
  if (s.reload) await page.reload();
  if (s.waitFor) await at(s.waitFor).waitFor({ timeout });
  // The secret that a page shows once, kept out of the picture: its text
  // becomes the same text with dots after the prefix.
  if (s.mask) {
    await at(s.mask).evaluate((el) => {
      el.textContent = el.textContent.replace(/(kro_)[\w-]+/g, '$1••••••••••••••••');
    });
  }
  if (s.scrollTo) {
    await at(s.scrollTo).evaluate(
      (el, offset) =>
        window.scrollTo(0, el.getBoundingClientRect().top + window.scrollY - offset),
      s.offset ?? 16,
    );
  }
  // Scroll a box of the page, such as a drawer, to an element in it.
  if (s.scrollIn) await at(s.scrollIn).evaluate((el) => el.scrollIntoView({ block: 'start' }));
  if (s.blur) {
    await page.evaluate(() => {
      const active = document.activeElement;
      if (active && active !== document.body) active.blur();
    });
  }
  if (s.wait) await page.waitForTimeout(s.wait);
  await settle(page);
}

// The password of admin, once this script set a new one. It stays in the
// work dir for the next call, and goes with it.
const ADMIN = join(work, 'admin-password.json');

// The password `user` signs in with now. A new password that admin gives a
// user revokes the tokens of that user, so admin itself signs in with the
// password of the stack, and each other user with a one-time password that
// admin sets with the token of the stack.
async function password(user) {
  if (user === 'admin') return read(ADMIN, null)?.password ?? stack.admin_password;
  const { users } = await ask('GET', '/api/users');
  const found = users.find((row) => row.username === user);
  if (!found) throw new Error(`the stack has no user ${user}`);
  const once = randomBytes(16).toString('hex');
  await ask('POST', `/api/users/${encodeURIComponent(found.id)}/password`, { password: once });
  return once;
}

// Sign in as `user`, with a new password when the page asks for one.
async function signIn(page, user) {
  const now = await password(user);
  SECRETS.add(now);
  await page.goto(`${stack.url}/login`);
  await page.fill('input[autocomplete=username]', user);
  await page.fill('input[autocomplete=current-password]', now);
  await page.click('button[type=submit]');
  const inside = page.waitForURL((url) => !url.pathname.startsWith('/login'));
  const change = page.locator('input[autocomplete=new-password]');
  await Promise.race([inside, change.first().waitFor()]).catch(() => {
    throw new Error(`${user} can not sign in: start from a stack where no one changed a password`);
  });
  if (!page.url().includes('/login')) return;
  const fresh = randomBytes(16).toString('hex');
  SECRETS.add(fresh);
  await change.nth(0).fill(fresh);
  await change.nth(1).fill(fresh);
  await page.click('button[type=submit]');
  await page.getByRole('status').waitFor();
  if (user === 'admin') {
    writeFileSync(ADMIN, JSON.stringify({ password: fresh }), { mode: 0o600 });
  }
  await page.fill('input[autocomplete=username]', user);
  await page.fill('input[autocomplete=current-password]', fresh);
  await page.click('button[type=submit]');
  await inside;
}

// Where the route of a shot is: Krönika, or the labs shell for base labs.
function base(shot) {
  if (shot.base === undefined) return stack.url;
  if (shot.base !== 'labs') throw new Error(`unknown base ${shot.base}`);
  if (!stack.labs_url) throw new Error('stack.json has no labs_url');
  return stack.labs_url;
}

function address(shot) {
  return shot.file
    ? pathToFileURL(resolve(work, shot.file)).href
    : `${base(shot)}${fill(shot.route)}`;
}

// The part of the page that the picture takes, in CSS pixels of the window.
async function frame(page, shot) {
  if (!shot.crop) return { x: 0, y: 0, width: WIDTH, height: shot.height ?? 900 };
  const box = await page.locator(fill(shot.crop)).first().boundingBox();
  if (!box) throw new Error(`${shot.crop} is not on the page`);
  return box;
}

// The box of a cropped element with some of the page around it. The window
// grows when the element is higher, so all of it is in view at once.
async function cropped(page, shot) {
  const part = page.locator(fill(shot.crop)).first();
  const pad = shot.pad ?? PAD;
  const { height } = await frame(page, shot);
  const window = Math.max(shot.height ?? 900, Math.ceil(height) + 2 * pad);
  await page.setViewportSize({ width: WIDTH, height: window });
  await part.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await page.waitForTimeout(300);
  const box = await frame(page, shot);
  const [x, y] = [Math.max(0, box.x - pad), Math.max(0, box.y - pad)];
  return {
    x,
    y,
    width: Math.min(WIDTH, box.x + box.width + pad) - x,
    height: Math.min(window, box.y + box.height + pad) - y,
  };
}

const meets = (a, b) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

// Whether an element that matches is in the picture and can be seen.
async function inFrame(page, selector, area) {
  for (const found of await page.locator(selector).all()) {
    if (!(await found.isVisible())) continue;
    const box = await found.boundingBox();
    if (box && box.width > 0 && box.height > 0 && meets(box, area)) return true;
  }
  return false;
}

// What is wrong with the page as the picture would show it, or null.
async function problem(page, shot) {
  const kronika = !shot.file && page.url().startsWith(stack.url);
  if (shot.user !== 'none' && kronika && new URL(page.url()).pathname === '/login') {
    return 'the page is the sign in';
  }
  const area = await frame(page, shot);
  for (const selector of shot.shows ?? []) {
    if (!(await inFrame(page, fill(selector), area))) return `it does not show ${selector}`;
  }
  const may = new Set(shot.may ?? []);
  for (const [state, selector] of Object.entries(STATES)) {
    if (!may.has(state) && (await inFrame(page, selector, area))) return `it shows ${state} data`;
  }
  const text = await page.evaluate(() => {
    const typed = [...document.querySelectorAll('input:not([type=password]), textarea, select')];
    return [document.body.innerText, ...typed.map((field) => field.value)].join('\n');
  });
  const held = privateText(text);
  return held && `its text holds ${held}`;
}

async function take(page, shot) {
  await page.setViewportSize({ width: WIDTH, height: shot.height ?? 900 });
  if (!shot.after) {
    await page.goto(address(shot));
    await settle(page);
  }
  for (const s of shot.steps ?? []) await step(page, s);
  const wrong = await problem(page, shot);
  if (wrong) throw new Error(wrong);
  const file = join(out, `${shot.name}.png`);
  const clip = shot.crop ? await cropped(page, shot) : undefined;
  await page.screenshot({ path: file, type: 'png', animations: 'disabled', clip });
  const extra = [...new Set(pngChunks(file))].filter((type) => !PNG_CHUNKS.has(type));
  if (extra.length) throw new Error(`the PNG holds ${extra.join(', ')}`);
  rmSync(join(out, `${shot.name}.failed.png`), { force: true });
  process.stdout.write(`   shot: ${shot.name} ${statSync(file).size} bytes\n`);
}

const { chromium } = await import(pathToFileURL(PLAYWRIGHT).href);
mkdirSync(out, { recursive: true });
const browser = await chromium.launch(
  process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE
    ? { executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE }
    : {},
);

// One page per theme and user, made when a shot needs it. The theme is
// saved before any script of the page runs, the way the theme button of
// Krönika saves it, so the page loads in that theme.
async function open(theme, user) {
  const context = await browser.newContext({
    viewport: { width: WIDTH, height: 900 },
    deviceScaleFactor: 2,
    colorScheme: theme,
    reducedMotion: 'reduce',
    locale: 'en-GB',
    timezoneId: 'Europe/Stockholm',
  });
  // The stack and local files only: a page that asks for more gets nothing,
  // so a picture never depends on the network.
  const allowed = [stack.url, stack.labs_url].filter(Boolean);
  await context.route('**/*', (route) => {
    const url = route.request().url();
    const local =
      allowed.some((prefix) => url.startsWith(prefix)) || /^(file|data|blob):/.test(url);
    return local ? route.continue() : route.abort();
  });
  await context.addInitScript((saved) => {
    try {
      localStorage.setItem('tumult.theme', saved);
    } catch {
      // file:// pages have no storage; the report follows colorScheme.
    }
  }, theme);
  const page = await context.newPage();
  page.on('pageerror', (error) => process.stderr.write(`pageerror: ${error.message}\n`));
  if (user !== 'none') await signIn(page, user);
  return page;
}

// The entries to take: all, or the named ones with those they come after.
function wanted() {
  if (!only.length) return shots;
  const names = new Set();
  for (const name of only) {
    for (let shot = byName.get(name); shot; shot = byName.get(shot.after)) names.add(shot.name);
  }
  return shots.filter((shot) => names.has(shot.name));
}

// A lab page and a file need no user. An entry that comes after another is
// on the page of that one.
function who(shot) {
  if (shot.after) return who(byName.get(shot.after));
  return shot.user ?? (shot.file || shot.base ? 'none' : 'admin');
}

const failed = new Set();
try {
  const open_pages = new Map();
  for (const shot of wanted()) {
    const key = `${shot.theme ?? 'light'} ${who(shot)}`;
    let page = null;
    try {
      if (failed.has(shot.after)) throw new Error(`${shot.after} failed`);
      if (!open_pages.has(key)) open_pages.set(key, await open(shot.theme ?? 'light', who(shot)));
      page = open_pages.get(key);
      await take(page, shot);
    } catch (error) {
      failed.add(shot.name);
      const [line] = String(error.message).split('\n');
      process.stdout.write(`   FAIL: ${shot.name}: ${line}\n`);
      await page
        ?.screenshot({ path: join(out, `${shot.name}.failed.png`) })
        .catch((lost) => process.stderr.write(`no picture of the failure: ${lost.message}\n`));
    }
  }
} finally {
  await browser.close();
}
if (failed.size) {
  process.stdout.write(`${failed.size} pictures failed: ${[...failed].join(' ')}\n`);
  process.exitCode = 1;
}
