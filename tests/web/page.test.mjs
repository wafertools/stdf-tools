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
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright-core';
import { lotFile } from './lot.mjs';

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
      // A damaged file is repaired as it is opened.
      const joined = want.exit_code !== 2 && want.files.length > 1;
      // These hold a wrong value that the specification gives no replacement for.
      const left = ['bad_FAR_cpu.stdf', 'bad_FAR_ver.stdf', 'bad_MODE_COD.stdf', 'bad_bin.stdf'].includes(name);
      assert.equal(badge, joined ? `${want.files.length} files joined` : left ? 'Not fully repaired' : want.exit_code === 1 ? 'Repaired' : HEALTH[want.exit_code]);
      assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Overview');

      if (want.exit_code === 2) {
        assert.deepEqual(await page.locator('[role=tab]').allInnerTexts(), ['Overview', 'Records', 'Report']);
        await page.getByRole('tab', { name: 'Records' }).click();
        await page.locator('[role=tabpanel] pre').waitFor();
        return;
      }
      assert.deepEqual(await page.locator('[role=tab]').allInnerTexts(), ['Overview', 'Problems', 'Records', 'Export', 'Report']);

      // Repair with the audit record off, so the bytes can be compared with the program's. A clean file is left as it
      // is until something asks for it, so there the option is set and the file is downloaded from Export.
      await page.getByRole('tab', { name: 'Problems' }).click();
      await page.getByText('Repair options').click();
      await page.getByLabel('Add an audit record (ATR) when the file changes').uncheck();
      await page.getByRole('button', { name: /^Repair( this file| again)?$/ }).last().click();
      await page.locator('.stale').waitFor({ state: 'hidden' });
      await page.locator('#detail h3.result').waitFor();
      await page.getByRole('tab', { name: 'Export' }).click();
      const first = page.getByRole('button', { name: /^Download file/ });
      await first.first().waitFor();
      if ((await first.count()) === 1) {
        const [dl] = await Promise.all([page.waitForEvent('download'), first.click()]);
        const got = readFileSync(await dl.path());
        const out = join(work, name + '.out');
        spawnSync(cli, [path, '-o', out, '--no-atr', '-q'], { encoding: 'utf8' });
        assert.ok(Buffer.compare(got, readFileSync(out)) === 0, 'the page and the program wrote different bytes');
        compared++;
      }

      // Joined files are downloaded together from the top, and are not offered for splitting.
      if (joined) {
        const [zipped] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: `Download ${want.files.length} files (zip)` }).click()]);
        assert.ok(zipped.suggestedFilename().endsWith('.separated.zip'), zipped.suggestedFilename());
        assert.equal(await page.getByRole('heading', { name: 'Split' }).count(), 0);
      }

      // Export: every table the page makes equals the command-line program's file.
      const exp = join(work, name + '.tables');
      spawnSync(cli, ['export', path, '-o', exp], { encoding: 'utf8' });
      const base = name.replace(/\.(stdf|atdf)$/, '');
      for (const t of ['parts', 'results', 'bins', 'wafers', 'lots']) {
        const [dl] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: `Download ${t} as CSV` }).click()]);
        assert.ok(Buffer.compare(readFileSync(await dl.path()), readFileSync(join(exp, `${base}.${t}.csv`))) === 0, `${t}: the page and the program wrote different tables`);
        tablesCompared++;
      }
      await page.getByRole('button', { name: 'Preview parts' }).click();
      await page.locator('#detail h4', { hasText: 'First rows of parts' }).waitFor();
      await page.getByRole('tab', { name: 'Records' }).click();
      await page.locator('[role=tabpanel] .rec').first().waitFor();
      await page.getByRole('button', { name: 'Original file' }).click();
      await page.locator('[role=tabpanel] pre').waitFor();
      await page.getByRole('button', { name: 'Current file' }).click();
      await page.getByRole('tab', { name: 'Report' }).click();
      await page.locator('[role=tabpanel] pre', { hasText: /\S/ }).waitFor();
      for (const choice of ['Repair report', 'JSON']) await page.getByRole('button', { name: choice }).click();
      await page.locator('[role=tabpanel] pre', { hasText: '"' }).waitFor();
      const [saved] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Save file' }).click()]);
      assert.ok(saved.suggestedFilename().endsWith('.report.json'), saved.suggestedFilename());
      await page.getByRole('tab', { name: 'Overview' }).click();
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
  await page.getByRole('tab', { name: 'Overview' }).focus();
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Problems');
  assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Problems');
  await page.keyboard.press('End');
  assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Report');
  await page.keyboard.press('Home');
  assert.equal(await page.locator('[role=tab][aria-selected=true]').innerText(), 'Overview');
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
  await page.getByRole('button', { name: 'Remove all' }).click();
  assert.equal(await page.locator('#start').isVisible(), true);
  await page.close();
  assert.deepEqual(problems, []);
});

test('a zip archive is opened as the files inside it', async () => {
  const { page, problems } = await fresh();
  const dir = mkdtempSync(join(tmpdir(), 'stdf-zip-'));
  const z = join(dir, 'lot.zip');
  // Two test files (one in a folder), plus a CSV that is not test data.
  writeFileSync(join(dir, 'notes.csv'), 'a,b\n1,2\n');
  spawnSync('zip', ['-q', z, 'notes.csv'], { cwd: dir });
  spawnSync('zip', ['-q', '-j', z, join(inputs, 'valid.stdf'), join(inputs, 'drop_PCR.stdf')]);
  await page.setInputFiles('#pick', z);
  await page.locator('#files li').nth(1).waitFor();
  await page.waitForFunction(() => document.querySelectorAll('#files .badge').length === 2 && ![...document.querySelectorAll('#files .badge')].some((b) => b.textContent === 'Reading'));
  const names = await page.locator('#files li button').evaluateAll((bs) => bs.map((b) => b.textContent));
  assert.ok(names.some((n) => n.includes('valid.stdf')) && names.some((n) => n.includes('drop_PCR.stdf')), names.join('|'));
  assert.ok((await page.locator('#warn').innerText()).includes('1 other file in the archive left out'));
  await page.close();
  rmSync(dir, { recursive: true, force: true });
  assert.deepEqual(problems, []);
});

const upload = (page, name, buffer) => page.setInputFiles('#pick', { name, mimeType: 'application/octet-stream', buffer });
const waitRead = (page, n) => page.waitForFunction((k) => document.querySelectorAll('#files li').length === k && ![...document.querySelectorAll('#files .badge')].some((b) => b.textContent === 'Reading'), n);

// Run the command-line program on a file and return what it printed.
function cliRun(args) {
  const r = spawnSync(cli, args, { encoding: 'utf8' });
  return { code: r.status, out: r.stdout, err: r.stderr };
}

test('split: each wafer is a complete file with the parts the command line finds', async () => {
  const { page, problems } = await fresh();
  const dir = mkdtempSync(join(tmpdir(), 'stdf-split-'));
  await upload(page, 'lot.stdf', lotFile('LOT9', [['W01', 10], ['W02', 7], ['W03', 12]]));
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Export' }).click();
  await page.getByRole('button', { name: 'Split by wafer' }).click();
  await page.getByRole('button', { name: 'Download LOT9_W03.stdf' }).waitFor();
  assert.equal(await page.getByRole('table', { name: 'Files made by the split' }).locator('tbody tr').count(), 3);
  for (const [w, parts] of [['W01', 10], ['W02', 7], ['W03', 12]]) {
    const [dl] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: `Download LOT9_${w}.stdf` }).click()]);
    const path = join(dir, `LOT9_${w}.stdf`);
    await dl.saveAs(path);
    const j = JSON.parse(cliRun(['inspect', '--json', path]).out);
    assert.equal(j.exit_code, 0, `${w} is clean`);
    assert.equal(j.files[0].parts, parts);
  }
  const [dl] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Download all files (zip)' }).click()]);
  assert.ok(String(dl.suggestedFilename()).endsWith('.split.zip'));
  // A choice that would make only one file is not offered.
  assert.equal(await page.getByRole('button', { name: 'By head' }).count(), 0);
  await page.close();
  rmSync(dir, { recursive: true, force: true });
  assert.deepEqual(problems, []);
});

test('split: a file that would give one file says there is nothing to split', async () => {
  const { page, problems } = await fresh();
  await upload(page, 'plain.stdf', readFileSync(join(inputs, 'valid.stdf')));
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Export' }).click();
  await page.getByText('there is nothing to split').waitFor();
  assert.equal(await page.getByRole('button', { name: /^Split/ }).count(), 0);
  await page.close();
  assert.deepEqual(problems, []);
});

test('merge: files of one lot join into one clean file', async () => {
  const { page, problems } = await fresh();
  const dir = mkdtempSync(join(tmpdir(), 'stdf-merge-'));
  await upload(page, 'a.stdf', lotFile('LOT1', [['W01', 8]]));
  await page.locator('#detail h2').waitFor();
  assert.equal(await page.getByRole('button', { name: /^Merge/ }).isDisabled(), true, 'one file cannot be merged');
  await upload(page, 'b.stdf', lotFile('LOT1', [['W02', 4]]));
  await waitRead(page, 2);
  await page.getByRole('button', { name: /^Merge/ }).click();
  await page.getByRole('heading', { name: 'Merge files' }).waitFor();
  await page.getByText('12 parts on 2 wafers expected.').waitFor();
  assert.equal(await page.getByRole('button', { name: 'Merge', exact: true }).isDisabled(), false);
  await page.getByRole('button', { name: 'Merge', exact: true }).click();
  await page.getByRole('button', { name: 'Download LOT1_merged.stdf' }).waitFor();
  const [dl] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Download LOT1_merged.stdf' }).click()]);
  const path = join(dir, 'm.stdf');
  await dl.saveAs(path);
  const j = JSON.parse(cliRun(['inspect', '--json', path]).out);
  assert.equal(j.exit_code, 0);
  assert.equal(j.files[0].parts, 12);
  assert.equal(j.files[0].wafers.length, 2);
  // Order: moving b first puts its wafer first.
  await page.getByRole('button', { name: 'Move a.stdf down' }).click();
  await page.getByText('12 parts on 2 wafers expected.').waitFor();
  await page.getByRole('button', { name: 'Merge', exact: true }).click();
  const [dl2] = await Promise.all([page.waitForEvent('download'), page.getByRole('button', { name: 'Download LOT1_merged.stdf' }).click()]);
  await dl2.saveAs(join(dir, 'm2.stdf'));
  assert.equal(JSON.parse(cliRun(['inspect', '--json', join(dir, 'm2.stdf')]).out).files[0].wafers[0].wafer, 'W02');
  await page.getByRole('button', { name: 'Back to files' }).click();
  await page.locator('#detail h2').waitFor();
  assert.equal(await page.getByRole('heading', { name: 'Merge files' }).count(), 0);
  await page.close();
  rmSync(dir, { recursive: true, force: true });
  assert.deepEqual(problems, []);
});

test('merge: another lot and the same wafer twice block it, in words', async () => {
  const { page, problems } = await fresh();
  await upload(page, 'a.stdf', lotFile('LOT1', [['W01', 8]]));
  await page.locator('#detail h2').waitFor();
  await upload(page, 'b.stdf', lotFile('LOT2', [['W01', 4]]));
  await waitRead(page, 2);
  await page.getByRole('button', { name: /^Merge/ }).click();
  await page.getByText('The files cannot be merged').waitFor();
  const text = await page.locator('[role=alert]').innerText();
  assert.ok(text.includes('different lot') && text.includes('LOT1') && text.includes('LOT2'), text);
  assert.ok(text.includes('same wafer W01'), text);
  assert.equal(await page.getByRole('button', { name: 'Merge', exact: true }).isDisabled(), true);
  // Taking a file out of the list unblocks nothing here (one file is left), and says to choose two.
  await page.getByLabel('Include b.stdf').uncheck();
  await page.getByText('Choose two or more files.').waitFor();
  await page.close();
  assert.deepEqual(problems, []);
});

test('the colour theme is chosen, kept across a reload and applied before the page paints', async () => {
  const { page, problems } = await fresh();
  const bg = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  assert.equal(await page.locator('#theme').inputValue(), 'auto');
  const options = await page.locator('#theme option').count();
  assert.equal(options, 16, 'Auto and fifteen themes');
  await page.selectOption('#theme', 'nord');
  assert.equal(await page.evaluate(() => document.documentElement.getAttribute('data-theme')), 'nord');
  assert.equal(await bg(), 'rgb(46, 52, 64)');
  assert.equal(await page.evaluate(() => document.querySelector('meta[name=theme-color]').content), '#2b303b', 'the window colour follows the theme');
  await page.reload();
  assert.equal(await page.locator('#theme').inputValue(), 'nord');
  assert.equal(await bg(), 'rgb(46, 52, 64)');
  // The saved theme is on <html> before any script of the page runs.
  await page.addInitScript(() => {});
  assert.equal(await page.evaluate(() => localStorage.getItem('stdf-tools:theme')), 'nord');
  await page.selectOption('#theme', 'high-contrast');
  assert.equal(await bg(), 'rgb(255, 255, 255)');
  await page.selectOption('#theme', 'auto');
  assert.equal(await page.evaluate(() => document.documentElement.hasAttribute('data-theme')), false);
  // Every theme draws every screen without an error.
  await upload(page, 'lot.stdf', lotFile('LOT9', [['W01', 6], ['W02', 5]]));
  await page.locator('#detail h2').waitFor();
  for (const t of await page.locator('#theme option').evaluateAll((os) => os.map((o) => o.value))) {
    await page.selectOption('#theme', t);
    for (const tab of ['Overview', 'Problems', 'Records', 'Export', 'Report']) await page.getByRole('tab', { name: tab }).click();
  }
  await page.close();
  assert.deepEqual(problems, []);
});

test('a valid file lists the usual records it lacks, and they can be added', async () => {
  const { page, problems } = await fresh();
  await page.setInputFiles('#pick', join(inputs, 'drop_HBR.stdf'));
  await page.getByRole('heading', { name: 'Not in this file (optional)' }).waitFor();
  assert.equal(await page.locator('.health .badge, #detail .badge').first().innerText(), 'Clean');
  const items = await page.locator('ul.usual li').allInnerTexts();
  assert.ok(items.some((t) => t.includes('(HBR)') && t.includes('Can be added.')), items.join('|'));
  assert.ok(items.some((t) => t.includes('(SDR)') && !t.includes('Can be added.')), items.join('|'));
  await page.getByRole('button', { name: 'Add HBR and TSR records' }).click();
  await page.locator('#detail h3.result').waitFor();
  assert.equal(await page.getByLabel(/records, counted from/).isChecked(), true);
  assert.equal(await page.locator('#detail .filehead .badge').innerText(), 'Repaired');
  assert.ok((await page.locator('.notice.added').innerText()).includes('1 HBR and 1 TSR'));
  assert.equal(await page.getByRole('button', { name: /^Repair( this file| again)?$/ }).count(), 0, 'no repair button while the result matches the options');
  const rows = await page.locator('table.issues tbody tr').allInnerTexts();
  assert.ok(rows.some((t) => t.includes('added at your request: 1 HBR')), rows.join('|'));
  assert.ok(rows.some((t) => t.includes('added at your request: 1 TSR')), rows.join('|'));
  await page.close();
  assert.deepEqual(problems, []);
});

test('in the desktop app, saving goes through the app and confirms are awaited', async () => {
  const { page, problems } = await fresh();
  // Stand in for the app. `engine` takes the same framed bytes as the native command and answers them with the
  // WebAssembly build of the same session, so the page's side of the channel is tested as the app uses it.
  const file = readFileSync(join(inputs, 'valid.stdf'));
  const second = readFileSync(join(inputs, 'drop_PCR.stdf'));
  await page.addInitScript((disk) => {
    window.savedCalls = [];
    const listeners = {};
    window.dropOnWindow = (path) => listeners['files-dropped']({ payload: { files: [{ path, name: path.split('/').pop(), size: disk[path].length }], note: null } });
    window.dropEmptyFolder = () => listeners['files-dropped']({ payload: { files: [], note: 'No STDF, ATDF or zip files in that folder.' } });
    let session;
    const engine = async (body) => {
      if (window.slow) await new Promise((r) => setTimeout(r, window.slow));
      session ??= import('./pkg/stdf_tools.js').then(async (m) => { await m.default(); return new m.Engine(); });
      const n = new DataView(body.buffer).getUint32(0, true);
      const request = JSON.parse(new TextDecoder().decode(body.subarray(4, 4 + n)));
      const data = request.path ? new Uint8Array(disk[request.path]) : body.slice(4 + n);
      const answer = (await session).handle(JSON.stringify(request), data);
      const json = new TextEncoder().encode(answer.json());
      let blobs = Array.from({ length: answer.count() }, (_, i) => answer.take(i));
      if (request.saveAs) { blobs.forEach((b) => window.savedCalls.push(['engine', request.saveAs, b.length])); blobs = []; }
      const out = new Uint8Array(4 + json.length + blobs.reduce((t, b) => t + 4 + b.length, 0));
      const view = new DataView(out.buffer);
      let at = 0;
      for (const part of [json, ...blobs]) { view.setUint32(at, part.length, true); out.set(part, at + 4); at += 4 + part.length; }
      return out.buffer;
    };
    window.__TAURI__ = {
      core: {
        invoke: async (cmd, arg, options) => {
          if (cmd === 'engine') return engine(arg);
          if (cmd === 'plugin:opener|open_url') { window.savedCalls.push([cmd, arg.url, 0]); return; }
          if (cmd === 'pick_files') return [{ path: '/disk/valid.stdf', name: 'valid.stdf', size: disk['/disk/valid.stdf'].length }];
          if (cmd === 'read_slice') return new Uint8Array(disk[arg.path].slice(arg.from, arg.to)).buffer;
          window.savedCalls.push([cmd, decodeURIComponent(options.headers['x-file-name']), arg.length]);
        },
      },
      event: { listen: async (name, f) => { listeners[name] = f; } },
      window: { getCurrentWindow: () => ({ onCloseRequested: async () => {} }) },
    };
    window.confirm = async () => false;
  }, { '/disk/valid.stdf': [...file], '/disk/drop_PCR.stdf': [...second] });
  await page.reload();
  // A dropped folder with nothing to open says so.
  await page.evaluate(() => window.dropEmptyFolder());
  await page.getByText('No STDF, ATDF or zip files in that folder.').first().waitFor();
  // Chosen in the app's dialog, and dropped on its window: both arrive as paths.
  await page.locator('#drop').click();
  await page.getByRole('tab', { name: 'Report' }).click();
  await page.locator('[role=tabpanel] pre', { hasText: /\S/ }).waitFor();
  await page.getByRole('button', { name: 'Save file' }).click();
  await page.waitForFunction(() => window.savedCalls.length === 1);
  const [cmd, name, length] = await page.evaluate(() => window.savedCalls[0]);
  assert.deepEqual([cmd, name], ['save_file', 'valid.summary.txt']);
  assert.ok(length > 0);
  // Slow work is seen to be running: the overlay counts the seconds, and the page behind it takes no input.
  await page.evaluate(() => { window.slow = 2600; window.dropOnWindow('/disk/drop_PCR.stdf'); });
  await page.getByText(/Reading drop_PCR\.stdf…\s*2 s/).waitFor();
  assert.equal(await page.evaluate(() => document.querySelector('header').inert), true);
  await page.locator('#busy').waitFor({ state: 'hidden' });
  assert.equal(await page.evaluate(() => { window.slow = 0; return document.querySelector('header').inert; }), false);
  await page.getByText('drop_PCR.stdf', { exact: true }).first().click();
  await page.getByRole('heading', { name: 'drop_PCR.stdf' }).waitFor();
  // A file the engine holds is saved by the app, without coming through the page.
  await page.getByRole('button', { name: 'Download repaired file' }).click();
  await page.waitForFunction(() => window.savedCalls.length === 2);
  const [from, saved, bytes] = await page.evaluate(() => window.savedCalls[1]);
  assert.deepEqual([from, saved.endsWith('.stdf')], ['engine', true]);
  assert.ok(bytes > second.length - 200);
  // A link would replace the app's window, so the app is asked to open it in the browser.
  await page.getByRole('button', { name: 'Help', exact: true }).click();
  await page.getByRole('menuitem', { name: 'About stdf-tools' }).click();
  await page.getByRole('link', { name: 'Source code' }).click();
  await page.waitForFunction(() => window.savedCalls.length === 3);
  assert.equal((await page.evaluate(() => window.savedCalls[2]))[1], 'https://github.com/wafertools/stdf-tools');
  await page.close();
  assert.deepEqual(problems, []);
});

test('Help opens the guide, About and the diagnostic information, by keyboard too', async () => {
  const { page, problems } = await fresh();
  const help = page.getByRole('button', { name: 'Help', exact: true });
  await help.focus();
  await page.keyboard.press('ArrowDown');
  assert.equal(await help.getAttribute('aria-expanded'), 'true');
  await page.keyboard.press('End');
  assert.equal(await page.evaluate(() => document.activeElement.textContent), 'About stdf-tools');
  await page.keyboard.press('Escape');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'help');
  assert.equal(await page.getByRole('menu').count(), 0);

  await page.setInputFiles('#pick', join(inputs, 'drop_PCR.stdf'));
  await page.locator('#busy').waitFor({ state: 'hidden' });
  await help.click();
  await page.getByRole('menuitem', { name: 'User guide' }).click();
  await page.locator('dialog.wide .dlg-body.guide').waitFor();
  await page.keyboard.press('Escape');
  await page.locator('dialog').waitFor({ state: 'detached' });

  await help.click();
  await page.getByRole('menuitem', { name: 'About stdf-tools' }).click();
  const version = readFileSync(join(root, 'Cargo.toml'), 'utf8').match(/^version = "(.+)"/m)[1];
  await page.locator('dialog dd', { hasText: version }).waitFor();
  await page.getByRole('button', { name: 'Close' }).click();
  assert.equal(await page.evaluate(() => document.activeElement.id), 'help');

  // What was done is there to copy, and nothing names the file.
  await help.click();
  await page.getByRole('menuitem', { name: /diagnostic/ }).click();
  const text = await page.getByRole('textbox', { name: 'Diagnostic information' }).inputValue();
  assert.match(text, /load +file 1 +[\d.]+ MB +[\d.]+ s/);
  assert.match(text, /Engine: WebAssembly/);
  assert.doesNotMatch(text, /drop_PCR/i);
  await page.close();
  assert.deepEqual(problems, []);
});

test('a name or path in an error is left out of the diagnostic information', async () => {
  const { page, problems } = await fresh();
  const out = await page.evaluate(async () => {
    const log = await import('./log.js');
    log.hide('My Secret Lot.dat');
    return [
      'cannot read /home/qzv/lots/AB12.stdf: denied',
      'C:\\Users\\qzv\\AB12.std.gz was not chosen',
      'My Secret Lot.dat: cannot decompress',
      'engine stopped (at /home/ci/.cargo/registry/src/x/zip-9.0/src/read.rs:12)',
    ].map(log.scrub);
  });
  assert.doesNotMatch(out.join('\n'), /qzv|AB12|Secret|registry/);
  assert.match(out[3], /read\.rs:12/);
  await page.close();
  assert.deepEqual(problems, []);
});

test('the guide reads on its own, and each of its contents links leads somewhere', async () => {
  const { page, problems } = await fresh();
  await page.goto(page.url().replace(/[^/]*$/, 'help.html'));
  const missing = await page.evaluate(() => [...document.querySelectorAll('a[href^="#"]')].filter((a) => !document.querySelector(a.getAttribute('href'))).map((a) => a.textContent));
  assert.deepEqual(missing, []);
  await page.close();
  assert.deepEqual(problems, []);
});

test('the desktop app has the same version as the program', () => {
  const version = (p) => readFileSync(join(root, p), 'utf8').match(/^version = "(.+)"/m)[1];
  assert.equal(version('src-tauri/Cargo.toml'), version('Cargo.toml'));
});

test('a problem found in many records is one row that opens', async () => {
  const { page, problems } = await fresh();
  // Six parts whose PTR runs on past its last field: the same problem six times.
  const rec = (typ, sub, body) => Buffer.from([body.length, 0, typ, sub, ...body]);
  const valid = readFileSync(join(inputs, 'valid.stdf'));
  const records = [];
  for (let at = 0; at < valid.length; at += 4 + valid.readUInt16LE(at)) records.push(valid.subarray(at, at + 4 + valid.readUInt16LE(at)));
  const long = records.map((r) => (r[2] === 15 && r[3] === 10 ? rec(15, 10, [...r.subarray(4, 12), 0, 0, 128, 63, 0, 0, 0]) : r));
  const first = long.findIndex((r) => r[2] === 5 && r[3] === 10);
  const last = long.findLastIndex((r) => r[2] === 5 && r[3] === 20);
  const parts = long.slice(first, last + 1);
  const data = Buffer.concat([...long.slice(0, first), ...parts, ...parts, ...parts, ...long.slice(last + 1)]);
  await upload(page, 'many.stdf', data);
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Problems' }).click();
  const group = page.locator('table.issues button[aria-expanded]').filter({ hasText: 'PTR · OPT_FLAG' });
  await group.waitFor();
  assert.equal(await group.getAttribute('aria-expanded'), 'false');
  assert.equal(await page.locator('table.issues tr.member').count(), 0);
  await group.click();
  assert.equal(await group.getAttribute('aria-expanded'), 'true');
  assert.ok((await page.locator('table.issues tr.member').count()) > 5);
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute('aria-expanded')), 'true', 'focus stays on the group');
  await page.close();
  assert.deepEqual(problems, []);
});

test('a changed option marks the result out of date', async () => {
  const { page, problems } = await fresh();
  await page.setInputFiles('#pick', join(inputs, 'drop_PCR.stdf'));
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Problems' }).click();
  await page.locator('#detail h3.result').waitFor();
  await page.getByText('Repair options').click();
  assert.equal(await page.locator('.stale').isHidden(), true);
  // Only the options that could change this file are offered.
  assert.equal(await page.getByLabel('Remove records with unknown types').count(), 0);
  await page.getByLabel('Add an audit record (ATR) when the file changes').uncheck();
  await page.locator('.stale').waitFor({ state: 'visible' });
  await page.getByRole('button', { name: 'Repair again' }).click();
  // The Result heading is already on the page from the first repair, so wait for the note itself.
  await page.locator('.stale').waitFor({ state: 'hidden', timeout: 10000 });
  await page.close();
  assert.deepEqual(problems, []);
});

test('a file with the same wafer twice is not offered for splitting', async () => {
  const { page, problems } = await fresh();
  await upload(page, 'twice.stdf', lotFile('LOT9', [['W01', 5], ['W01', 4]]));
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Export' }).click();
  await page.getByText('there is nothing to split').waitFor();
  await page.close();
  assert.deepEqual(problems, []);
});

const ATDF = [
  'FAR:A|4|2|S',
  'MIR:LOT1|PART|JOB|NODE|TESTER|8:00:00 1-JAN-2020|8:00:00 1-JAN-2020|OP|P|1',
  'PIR:1|1',
  'PRR:1|1|A1|0|Q|1|1|2|3',
  'MRR:9:00:00 1-JAN-2020',
  '',
].join('\n');

test('an ATDF file shows ATDF fields, is edited in ATDF terms, and switches to STDF', async () => {
  const { page, problems } = await fresh();
  try {
    await upload(page, 'view.atdf', Buffer.from(ATDF));
    await page.locator('#detail h2').waitFor();
    await page.getByRole('tab', { name: 'Records' }).click();
    const views = page.getByRole('group', { name: 'Show fields as' });
    const pressed = () => views.locator('[aria-pressed=true]').innerText();
    const prr = page.locator('.rec', { has: page.locator('.name', { hasText: 'PRR' }) });
    const cell = prr.locator('.fields > span[data-f="Pass/Fail Code"]');
    // The repaired field is blank, and stays shown although blank fields are hidden.
    await cell.waitFor();
    assert.equal(await pressed(), 'ATDF');
    assert.match(await cell.innerText(), /blank/);

    // The issue leads to the field, in either view.
    await page.getByRole('tab', { name: 'Problems' }).click();
    await page.getByRole('button', { name: /^PRR · Pass\/Fail Code/ }).click();
    await prr.locator('.fields > span.bad[data-f="Pass/Fail Code"]').waitFor();

    await page.getByLabel('Edit', { exact: true }).check();
    await prr.getByRole('button', { name: 'Edit Pass/Fail Code' }).click();
    const box = prr.getByRole('textbox', { name: 'New value for Pass/Fail Code' });
    await box.fill('Q');
    await box.press('Enter');
    await prr.locator('.editor .err', { hasText: 'is not P or F' }).waitFor();
    await box.fill('F');
    await box.press('Enter');
    await prr.locator('.fields > span[data-f="Pass/Fail Code"]', { hasText: 'F (edited' }).waitFor();

    await views.getByRole('button', { name: 'STDF' }).click();
    await prr.locator('.fields > span[data-f="PART_FLG"]').waitFor();
    // The same issue leads to the STDF field in the STDF view.
    await page.getByRole('tab', { name: 'Problems' }).click();
    await page.getByRole('button', { name: /^PRR · Pass\/Fail Code/ }).first().click();
    await prr.locator('.fields > span.bad[data-f="PART_FLG"]').waitFor();
    assert.equal(await page.getByLabel('Edit', { exact: true }).isChecked(), true);
    // The choice is kept while the page is open.
    await page.getByRole('tab', { name: 'Overview' }).click();
    await page.getByRole('tab', { name: 'Records' }).click();
    await prr.locator('.fields > span[data-f="PART_FLG"]').waitFor();
    assert.equal(await pressed(), 'STDF');
  } finally {
    await page.close();
  }
  assert.deepEqual(problems, []);
});

test('an STDF file opens with STDF fields', async () => {
  const { page, problems } = await fresh();
  await upload(page, 'lot.stdf', lotFile('LOT9', [['W01', 5]]));
  await page.locator('#detail h2').waitFor();
  await page.getByRole('tab', { name: 'Records' }).click();
  await page.locator('.rec .fields > span[data-f="STDF_VER"]').first().waitFor();
  assert.equal(await page.getByRole('group', { name: 'Show fields as' }).locator('[aria-pressed=true]').innerText(), 'STDF');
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
