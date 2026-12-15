// Drives the web page in a real browser: every example file is loaded, every tab is visited, nothing may log an
// error, and the repaired bytes the page offers must equal the command-line program's output.
//
// Needs, built beforehand from the repository root:
//   wasm-pack build -t web --release --out-dir web/pkg --no-default-features --features wasm
//   cargo build --release
// and a Chrome: CHROME_PATH, or one of the usual system locations (Playwright's own Chromium is not used).

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const web = join(root, 'web');
const inputs = join(root, 'examples/input');
const HEALTH = ['Clean', 'Repairable', 'Unreadable'];

if (!existsSync(join(web, 'pkg/stdf_tools.js'))) {
  throw new Error('web/pkg is missing: run  wasm-pack build -t web --release --out-dir web/pkg --no-default-features --features wasm');
}
const target = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], { cwd: root, encoding: 'utf8' })).target_directory;
const cli = join(target, 'release/stdf-tools');
if (!existsSync(cli)) throw new Error('the release binary is missing: run  cargo build --release');

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.svg': 'image/svg+xml', '.png': 'image/png', '.ico': 'image/x-icon' };
const server = createServer((req, res) => {
  const path = join(web, decodeURIComponent(new URL(req.url, 'http://x').pathname).replace(/^\/$/, '/index.html'));
  if (!path.startsWith(web) || !existsSync(path)) { res.writeHead(404).end(); return; }
  res.writeHead(200, { 'content-type': TYPES[extname(path)] || 'application/octet-stream' }).end(readFileSync(path));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}/`;

async function launch() {
  const candidates = [process.env.CHROME_PATH, '/usr/bin/google-chrome', '/usr/bin/google-chrome-stable', '/usr/bin/chromium', '/usr/bin/chromium-browser'].filter(Boolean);
  const path = candidates.find((p) => existsSync(p));
  if (!path) throw new Error('no Chrome found: set CHROME_PATH');
  return chromium.launch({ executablePath: path, headless: true });
}
const browser = await launch();
const work = mkdtempSync(join(tmpdir(), 'stdf-tools-web-'));

async function fresh() {
  const page = await browser.newPage({ acceptDownloads: true });
  const problems = [];
  page.on('console', (m) => { if (m.type() === 'error') problems.push('console: ' + m.text()); });
  page.on('pageerror', (e) => problems.push('page error: ' + e.message));
  page.on('dialog', (d) => d.accept());
  await page.goto(base);
  return { page, problems };
}

let compared = 0;
let tablesCompared = 0;
const files = readdirSync(inputs).filter((f) => /\.(stdf|atdf)$/.test(f)).sort();

for (const name of files) {
  test(`${name}: every tab loads, health matches the program, repaired bytes match`, async () => {
    const { page, problems } = await fresh();
    try {
      const path = join(inputs, name);
      await page.setInputFiles('#pick', path);
      await page.locator('#detail h2').waitFor();
      assert.equal(await page.locator('#detail h2').innerText(), name);

      // Health agrees with `stdf-tools inspect`.
      const want = JSON.parse(spawnSync(cli, ['inspect', '--json', path], { encoding: 'utf8' }).stdout);
      const badge = await page.locator('#detail .badge').first().innerText();
      assert.equal(badge, HEALTH[want.exit_code]);
      assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Inspect');

      if (want.exit_code === 2) {
        assert.deepEqual(await page.locator('[role=tab]').allInnerTexts(), ['Inspect', 'Original']);
        await page.getByRole('tab', { name: 'Original' }).click();
        await page.locator('[role=tabpanel] pre').waitFor();
        return;
      }
      assert.deepEqual(await page.locator('[role=tab]').allInnerTexts(), ['Inspect', 'Repair', 'Records', 'Export', 'Original']);

      // Repair with the audit record off, so the bytes can be compared with the program's.
      await page.getByRole('tab', { name: 'Repair' }).click();
      await page.getByLabel('Add an audit record (ATR) when the file changes').uncheck();
      await page.getByRole('button', { name: 'Repair', exact: true }).click();
      await page.locator('#detail h3', { hasText: 'Result' }).waitFor();
      const first = page.getByRole('button', { name: /^Download (repaired )?file/ }).first();
      const pieces = await page.getByRole('button', { name: /^Download (repaired )?file/ }).count();
      if (pieces === 1) {
        const [dl] = await Promise.all([page.waitForEvent('download'), first.click()]);
        const got = readFileSync(await dl.path());
        const out = join(work, name + '.out');
        spawnSync(cli, [path, '-o', out, '--no-atr', '-q'], { encoding: 'utf8' });
        assert.ok(Buffer.compare(got, readFileSync(out)) === 0, 'the page and the program wrote different bytes');
        compared++;
      }

      await page.getByRole('tab', { name: 'Records' }).click();
      await page.locator('[role=tabpanel] .rec').first().waitFor();
      // Export: every table the page makes equals the command-line program's file.
      await page.getByRole('tab', { name: 'Export' }).click();
      await page.getByLabel(/^\s*Results:/).check();
      await page.getByRole('button', { name: 'Prepare tables' }).click();
      await page.locator('#detail h3', { hasText: 'Tables' }).waitFor();
      const exp = join(work, name + '.tables');
      spawnSync(cli, ['export', path, '-o', exp], { encoding: 'utf8' });
      const base = name.replace(/\.(stdf|atdf)$/, '');
      for (const t of ['parts', 'results', 'bins', 'wafers', 'lots']) {
        const [dl] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: `Download ${t} as CSV` }).click()]);
        assert.ok(Buffer.compare(readFileSync(await dl.path()), readFileSync(join(exp, `${base}.${t}.csv`))) === 0, `${t}: the page and the program wrote different tables`);
        tablesCompared++;
      }
      await page.getByRole('tab', { name: 'Original' }).click();
      await page.locator('[role=tabpanel] pre').waitFor();
      await page.getByRole('tab', { name: 'Inspect' }).click();
      await page.locator('[role=tabpanel] .health').waitFor();
    } finally {
      await page.close();
    }
    assert.deepEqual(problems, []);
  });
}

test('tabs follow the keyboard pattern', async () => {
  const { page, problems } = await fresh();
  await page.setInputFiles('#pick', join(inputs, 'valid.stdf'));
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Inspect' }).focus();
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Repair');
  assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Repair');
  await page.keyboard.press('End');
  assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Original');
  await page.keyboard.press('Home');
  assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Inspect');
  // Only the selected tab is in the tab order.
  assert.deepEqual(await page.locator('[role=tab]').evaluateAll((t) => t.map((x) => x.tabIndex)), [0, -1, -1, -1, -1]);
  await page.close();
  assert.deepEqual(problems, []);
});

test('several files: add, switch, remove, start again', async () => {
  const { page, problems } = await fresh();
  await page.setInputFiles('#pick', join(inputs, 'valid.stdf'));
  await page.locator('#detail h2').waitFor();
  await page.setInputFiles('#pick', join(inputs, 'drop_PCR.stdf'));
  await page.locator('#files li').nth(1).waitFor();
  await page.waitForFunction(() => document.querySelectorAll('#files .badge')[1]?.textContent !== 'Reading');
  assert.equal(await page.locator('#files li').count(), 2);
  assert.equal(await page.locator('#detail h2').innerText(), 'valid.stdf', 'adding a file keeps the current one');
  await page.locator('#files li').nth(1).locator('button').first().click();
  assert.equal(await page.locator('#detail h2').innerText(), 'drop_PCR.stdf');
  assert.equal(await page.locator('#files li button[aria-current=true]').count(), 1);
  await page.getByRole('button', { name: 'Remove drop_PCR.stdf' }).click();
  assert.equal(await page.locator('#files li').count(), 1);
  assert.equal(await page.locator('#detail h2').innerText(), 'valid.stdf');
  await page.getByRole('button', { name: 'Start again' }).click();
  assert.equal(await page.locator('#start').isVisible(), true);
  await page.close();
  assert.deepEqual(problems, []);
});

test('a changed option marks the result out of date', async () => {
  const { page, problems } = await fresh();
  await page.setInputFiles('#pick', join(inputs, 'drop_PCR.stdf'));
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Repair' }).click();
  await page.getByRole('button', { name: 'Repair', exact: true }).click();
  await page.locator('#detail h3', { hasText: 'Result' }).waitFor();
  assert.equal(await page.locator('.stale').isHidden(), true);
  await page.getByLabel('Remove records with unknown types').check();
  assert.equal(await page.locator('.stale').isVisible(), true);
  await page.getByRole('button', { name: 'Repair again' }).click();
  await page.locator('#detail h3', { hasText: 'Result' }).waitFor();
  assert.equal(await page.locator('.stale').isHidden(), true);
  await page.close();
  assert.deepEqual(problems, []);
});

test('the byte comparison ran for the single-file examples', () => {
  assert.ok(compared >= 25, `only ${compared} files were compared byte for byte`);
});

test('the tables were compared for the readable examples', () => {
  assert.ok(tablesCompared >= 5 * 25, `only ${tablesCompared} tables were compared`);
});

test.after(async () => {
  await browser.close();
  server.close();
  rmSync(work, { recursive: true, force: true });
});
