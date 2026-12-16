import { zip } from './zip.js';
import { initTheme } from './theme.js';
import { createEngine, pathFile } from './engine.js';
import { initHelp, openGuide } from './help.js';
import * as log from './log.js';

const $ = (id) => document.getElementById(id);
initTheme($('theme'));
const GB = 1024 ** 3;
// Set when the page runs inside the desktop app (src-tauri). There, `confirm` answers with a promise and a download
// link does nothing, so every `confirm` is awaited and saving goes through the app's own dialog.
const desktop = window.__TAURI__;
const worker = createEngine(desktop);
let nextReq = 1;
const waiting = new Map();
// Every loaded file: { id, file, info (the Inspect summary), text, res (the repaired file, once made), opts, ... }
const files = new Map();
let nextId = 1;
let current = null;
let hideMissing = false;

worker.onmessage = (e) => {
  const m = e.data;
  const w = waiting.get(m.req ?? `r${m.id}`);
  if (!w) return;
  waiting.delete(m.req ?? `r${m.id}`);
  m.type === 'error' ? w.reject(new Error(m.message)) : w.resolve(m);
};
worker.onerror = (e) => {
  log.record({ what: 'engine', error: e.message || 'unknown error' });
  alert('The engine could not start: ' + (e.message || 'unknown error'));
};
window.addEventListener('error', (e) => log.record({ what: 'page', error: `${e.message} (${String(e.filename).split('/').pop()}:${e.lineno})` }));
window.addEventListener('unhandledrejection', (e) => log.record({ what: 'page', error: e.reason?.message || e.reason }));

function ask(msg, transfer, key) {
  const req = key ?? nextReq++;
  if (msg.name) log.hide(msg.path, msg.name);
  const t0 = performance.now();
  // Noted before sending: the bytes of a file go with the message.
  const entry = { what: msg.type, file: msg.id, bytes: msg.id != null ? files.get(msg.id)?.file.size : undefined };
  const note = (error) => log.record({ ...entry, seconds: (performance.now() - t0) / 1000, error });
  return new Promise((resolve, reject) => {
    waiting.set(req, { resolve: (m) => { note(); resolve(m); }, reject: (e) => { note(e.message); reject(e); } });
    worker.postMessage({ ...msg, req }, transfer || []);
  });
}

function el(tag, attrs = {}, ...kids) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') n.className = v;
    else if (k.startsWith('on')) n.addEventListener(k.slice(2), v);
    else n.setAttribute(k, v);
  }
  for (const k of kids) n.append(k);
  return n;
}

function size(n) {
  return n >= GB ? (n / GB).toFixed(2) + ' GB' : n >= 1048576 ? (n / 1048576).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB';
}
const num = (n) => (n == null ? '–' : Number(n).toLocaleString('en-GB'));
const plural = (n, word) => `${num(n)} ${word}${n === 1 ? '' : 's'}`;
const when = (t) => (t ? new Date(t * 1000).toISOString().slice(0, 19).replace('T', ' ') : '–');
const say = (text) => { $('live').textContent = ''; setTimeout(() => { $('live').textContent = text; }, 30); };
// The overlay shown while the engine works. It appears only if the work takes a moment, so quick work does not flash,
// and then counts the seconds, so that a long job is seen to be running. While it is up the page behind it is inert.
const WAIT_MS = 250;
let busySince = 0;
let busyShow = 0;
let busyTick = 0;
function busy(text) {
  const behind = [document.querySelector('header'), $('start'), $('results')];
  if (!text) {
    clearTimeout(busyShow);
    clearInterval(busyTick);
    busySince = 0;
    $('busy').hidden = true;
    for (const n of behind) n.inert = false;
    return;
  }
  $('busy-text').textContent = text;
  if (busySince) return;
  busySince = performance.now();
  $('busy-time').textContent = '';
  busyShow = setTimeout(() => {
    $('busy').hidden = false;
    for (const n of behind) n.inert = true;
  }, WAIT_MS);
  busyTick = setInterval(() => {
    const s = Math.floor((performance.now() - busySince) / 1000);
    if (s >= 2) $('busy-time').textContent = ` ${s} s`;
  }, 500);
}

// Do a piece of work behind the overlay. A failure is reported, and the overlay goes either way.
async function working(text, work) {
  busy(text);
  try {
    return await work();
  } catch (err) {
    alert(`${text.replace(/…$/, '')} failed: ${err.message || err}`);
    return undefined;
  } finally {
    busy('');
  }
}

const HEALTH = ['Clean', 'Repairable', 'Unreadable'];
const defaultOpts = () => ({ format: 'auto', to: 'keep', synthesise: true, dropUnknown: false, dropUnclosed: false, addSummaries: false, addAtr: true });

// ---- tabs (WAI-ARIA tabs pattern: roving focus, arrow keys, Home and End) -------------------------------------------
function tabset(label, names, active, idBase, onOpen) {
  const list = el('div', { role: 'tablist', 'aria-label': label });
  const panel = el('div', { role: 'tabpanel', id: idBase + '-panel' });
  const slug = (n) => `${idBase}-tab-${n.toLowerCase().replace(/\W+/g, '-')}`;
  const btns = names.map((n) => el('button', { role: 'tab', type: 'button', id: slug(n), 'aria-controls': idBase + '-panel', onclick: () => open(n) }, n));
  list.append(...btns);
  let token = 0;
  let now = active;
  const open = (n) => {
    now = n;
    btns.forEach((b) => { const on = b.textContent === n; b.setAttribute('aria-selected', String(on)); b.tabIndex = on ? 0 : -1; });
    // On a narrow screen the tab row scrolls sideways; keep the open tab in view.
    const sel = btns.find((b) => b.textContent === n);
    if (sel && list.scrollWidth > list.clientWidth) list.scrollLeft = Math.max(0, sel.offsetLeft - list.offsetLeft - 24);
    panel.setAttribute('aria-labelledby', slug(n));
    panel.textContent = '';
    const mine = ++token;
    onOpen(n, panel, () => mine === token);
  };
  list.addEventListener('keydown', (e) => {
    const i = btns.indexOf(document.activeElement);
    if (i < 0) return;
    const to = { ArrowRight: (i + 1) % btns.length, ArrowLeft: (i + btns.length - 1) % btns.length, Home: 0, End: btns.length - 1 }[e.key];
    if (to == null) return;
    e.preventDefault();
    btns[to].focus();
    open(btns[to].textContent);
  });
  return { list, panel, open, start: () => open(active), current: () => now };
}

// The guide's section for each tab.
const SECTIONS = { Inspect: 'inspect', Repair: 'repair', Records: 'records', Export: 'export', Split: 'split', Original: 'records' };
initHelp({ button: $('help'), desktop, about: () => ask({ type: 'about' }) });

// ---- start screen ----------------------------------------------------------------------------------------------
const drop = $('drop');
drop.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); choose(); } });
drop.addEventListener('click', (e) => { if (e.target !== $('pick')) { e.preventDefault(); choose(); } });
for (const t of ['dragenter', 'dragover']) drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.add('over'); });
for (const t of ['dragleave', 'drop']) drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.remove('over'); });
drop.addEventListener('drop', (e) => load([...e.dataTransfer.files]));
// The desktop app chooses files through the system's dialog and is told the paths of files dropped on it, so their
// bytes never pass through the page.
async function choose() {
  if (!desktop) return $('pick').click();
  load((await desktop.core.invoke('pick_files')).map((f) => pathFile(desktop, f)));
}
desktop?.event.listen('files-dropping', () => busy('Looking for files…'));
desktop?.event.listen('files-dropped', async (e) => {
  drop.classList.remove('over');
  busy('');
  const { files: dropped, note } = e.payload;
  await load(dropped.map((f) => pathFile(desktop, f)));
  // What the app has to say about a dropped folder, beside anything loading the files said.
  if (!note) return;
  const warn = $('warn');
  warn.textContent = warn.hidden ? note : `${warn.textContent} ${note}`;
  warn.hidden = false;
  say(warn.textContent);
  if ($('start').hidden) alert(warn.textContent);
});
desktop?.event.listen('tauri://drag-enter', () => drop.classList.add('over'));
desktop?.event.listen('tauri://drag-leave', () => drop.classList.remove('over'));
$('pick').addEventListener('change', (e) => { const list = [...e.target.files]; e.target.value = ''; load(list); });
$('add').addEventListener('click', choose);
$('again').addEventListener('click', async () => {
  if ([...files.values()].some((x) => x.res?.edited) && !(await confirm('Some files have edits that are not saved. Start again and lose them?'))) return;
  for (const id of files.keys()) worker.postMessage({ type: 'free', id });
  files.clear();
  current = null;
  $('results').hidden = true;
  $('start').hidden = false;
  say('Cleared. Choose files to start.');
});

// A zip archive is opened here: each STDF or ATDF file inside is added as a file of its own.
async function openArchives(list) {
  const out = [];
  const notes = [];
  for (const f of list) {
    const head = new Uint8Array(await f.slice(0, 4).arrayBuffer());
    const zipped = head[0] === 0x50 && head[1] === 0x4b && (head[2] === 3 || head[2] === 5);
    if (!zipped) { out.push(f); continue; }
    try {
      busy(`Opening ${f.name}…`);
      const buf = f.path ? undefined : await f.arrayBuffer();
      const m = await ask({ type: 'unzip', path: f.path, buf }, buf && [buf]);
      for (const x of m.files) out.push(new File([x.buf], x.name));
      if (!m.files.length) notes.push(`${f.name}: no STDF or ATDF files in the archive.`);
      else if (m.skipped) notes.push(`${f.name}: ${plural(m.skipped, 'other file')} in the archive left out.`);
    } catch (err) {
      notes.push(`${f.name}: cannot open the archive: ${err.message}`);
    }
    busy('');
  }
  return { list: out, notes };
}

async function load(picked) {
  if (!picked.length) return;
  const warn = $('warn');
  warn.hidden = true;
  const opened = await openArchives(picked);
  const list = opened.list;
  if (opened.notes.length) {
    warn.textContent = opened.notes.join(' ');
    warn.hidden = false;
    say(warn.textContent);
    if (!list.length && $('start').hidden) alert(warn.textContent);
  }
  if (!list.length) return;
  // The limits on size are the browser tab's; the desktop app has the machine's memory.
  const tooBig = desktop ? null : list.find((f) => f.size > 3 * GB);
  if (tooBig) {
    warn.textContent = `${tooBig.name} is ${size(tooBig.size)}. A browser tab can use at most 4 GB of memory, so files over 3 GB cannot be opened here. Use the command-line tool for this file.`;
    warn.hidden = false;
    $('start').hidden ? alert(warn.textContent) : null;
    return;
  }
  const held = [...files.values()].reduce((a, x) => a + x.file.size, 0);
  const total = list.reduce((a, f) => a + f.size, 0) + held;
  if (!desktop && total > GB && !(await confirm(`The files are ${size(total)} in total. The browser needs about the same amount of memory again to work on them, and may stop if the files are badly damaged. Continue?`))) return;

  const first = !files.size;
  $('start').hidden = true;
  $('results').hidden = false;
  const added = list.map((file) => {
    const entry = { id: nextId++, file, info: null, text: '', res: null, opts: defaultOpts(), editing: false };
    files.set(entry.id, entry);
    return entry;
  });
  renderList();
  let n = 0;
  for (const entry of added) {
    $('files-note').hidden = false;
    $('files-note').textContent = `Reading ${++n} of ${added.length}…`;
    say($('files-note').textContent);
    busy(`Reading ${entry.file.name}${added.length > 1 ? ` (${n} of ${added.length})` : ''}…`);
    try {
      const { path } = entry.file;
      const buf = path ? undefined : await entry.file.arrayBuffer();
      const m = await ask({ type: 'load', id: entry.id, name: entry.file.name, path, buf }, buf && [buf]);
      entry.info = m.info;
      entry.text = m.text;
    } catch (err) {
      entry.info = { exit_code: 2, fatal: String(err.message), files: [], top_defects: [], errors: 1, warnings: 0, format: '', bytes: 0 };
    }
    renderList();
    if (first && entry === added[0]) select(entry.id);
  }
  busy('');
  $('files-note').hidden = true;
  say(`${plural(added.length, 'file')} read.`);
  memoryNote();
}

function memoryNote() {
  const held = [...files.values()].reduce((a, x) => a + x.file.size, 0);
  const note = $('files-note');
  note.hidden = held <= GB;
  if (held > GB) note.textContent = `${size(held)} is held in memory. Remove files you no longer need.`;
}

function renderList() {
  const ul = $('files');
  ul.textContent = '';
  $('files-n').textContent = `(${files.size})`;
  for (const [id, e] of files) {
    const h = e.info ? e.info.exit_code : null;
    const joined = e.info && e.info.files && e.info.files.length > 1 ? ` · ${e.info.files.length} files joined` : '';
    const state = e.res?.edited ? ' · edited' : e.res && !e.res.fatal ? ' · repaired' : '';
    const b = el('button', { type: 'button', 'aria-current': String(id === current) },
      el('span', { class: h == null ? 'badge' : `badge b${h}` }, h == null ? 'Reading' : HEALTH[h]),
      el('span', { class: 'name' }, e.file.name), el('small', {}, size(e.file.size) + joined + state));
    b.addEventListener('click', () => { if (e.info) select(id); });
    const rm = el('button', { type: 'button', class: 'bare small', 'aria-label': `Remove ${e.file.name}`, onclick: () => remove(id) }, 'Remove');
    ul.append(el('li', { class: 'file' }, b, rm));
  }
  const pieces = [...files.values()].reduce((a, x) => a + (x.res ? x.res.pieces : 0), 0);
  $('zip').hidden = pieces < 2;
  $('merge-open').disabled = [...files.values()].filter((e) => e.info && e.info.exit_code !== 2).length < 2;
  $('merge-open').setAttribute('aria-current', String(merge.open));
}

async function remove(id) {
  const e = files.get(id);
  if (e?.res?.edited && !(await confirm(`${e.file.name} has edits that are not saved. Remove it and lose them?`))) return;
  worker.postMessage({ type: 'free', id });
  files.delete(id);
  if (!files.size) { $('again').click(); return; }
  renderList();
  memoryNote();
  if (merge.open) { merge.result = null; merge.name = ''; drawMerge(); say(`${e.file.name} removed.`); return; }
  if (current === id) select(files.keys().next().value);
  say(`${e.file.name} removed.`);
}

$('merge-open').addEventListener('click', openMerge);

$('zip').addEventListener('click', () => working('Building the zip file…', async () => {
  const out = [];
  const used = new Set();
  for (const [id, { file, res }] of files) {
    if (!res) continue;
    for (let p = 0; p < res.pieces; p++) {
      const { bytes } = await ask({ type: 'piece', id, piece: p });
      out.push({ name: unique(used, outName(file.name, res, p)), bytes });
    }
    const { text } = await ask({ type: 'text', id });
    out.push({ name: unique(used, stem(file.name) + '.report.txt'), bytes: new TextEncoder().encode(text) });
  }
  save(zip(out), 'stdf-tools-results.zip');
}));

// Save a file the engine holds. The desktop app writes it straight from the engine, without passing it through the page.
function download(request, name, type = '') {
  return working(`Saving ${name}…`, async () => {
    if (desktop) return ask({ ...request, saveAs: name });
    const { bytes } = await ask(request);
    save(new Blob([bytes], { type }), name);
  });
}
function stem(name) { return name.replace(/\.(gz|bz2)$/i, '').replace(/\.(stdf|atdf|std|atd)$/i, ''); }
function outName(name, res, p) {
  const n = stem(name);
  return res.pieces > 1 ? `${n}_${String(p + 1).padStart(3, '0')}.${res.ext}` : `${n}.repaired.${res.ext}`;
}
function unique(used, name) {
  let out = name, i = 2;
  while (used.has(out)) out = name.replace(/(\.[^.]+)?$/, `_${i++}$1`);
  used.add(out);
  return out;
}
// Problems that are still in the file as it would be downloaded now: values the tool left as they are because the spec
// does not say what they should be. After edits only the check made after the edits counts.
function leftInFile(res, piece) {
  return res.report.issues.filter((i) => i.action === 'left as it is' && i.severity !== 'info' && (!res.edited || i.edit)
    && (i.piece == null || i.piece === piece));
}
async function save(blob, name) {
  if (desktop) {
    try {
      await desktop.core.invoke('save_file', new Uint8Array(await blob.arrayBuffer()), { headers: { 'x-file-name': encodeURIComponent(name) } });
    } catch (err) {
      alert(`${name} was not saved: ${err}`);
    }
    return;
  }
  const a = el('a', { href: URL.createObjectURL(blob), download: name });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
}


// ---- one file ----------------------------------------------------------------------------------------------------
function select(id, tab = 'Inspect', focus = true) {
  current = id;
  merge.open = false;
  renderList();
  const entry = files.get(id);
  const { file, info } = entry;
  const d = $('detail');
  d.textContent = '';
  const title = el('h2', { tabindex: '-1' }, file.name);
  d.append(title, el('div', {}, el('span', { class: `badge b${info.exit_code}` }, HEALTH[info.exit_code]),
    `${info.format || ''} · ${size(file.size)}`));
  const readable = info.exit_code !== 2;
  const names = readable ? ['Inspect', 'Repair', 'Records', 'Export', 'Split', 'Original'] : ['Inspect', 'Original'];
  const tabs = tabset('Views of this file', names, names.includes(tab) ? tab : 'Inspect', `f${id}`, (name, panel, live) => {
    if (name === 'Inspect') panel.append(inspectView(entry));
    else if (name === 'Repair') panel.append(repairView(entry));
    else if (name === 'Records') {
      (async () => {
        if (!entry.res) { panel.append(el('p', { class: 'dim' }, 'Repairing the file with the default options first…')); await runRepair(entry); }
        if (!live()) return;
        panel.textContent = '';
        panel.append(recordsView(id, entry));
      })();
    } else if (name === 'Export') exportView(entry, panel, live);
    else if (name === 'Split') splitView(entry, panel);
    else if (name === 'Original') panel.append(originalView(file));
  });
  entry.show = (name) => tabs.open(name);
  // Help for the open tab, beside the tabs: the question is answered where it comes up.
  const help = el('button', { type: 'button', class: 'help-here', onclick: () => openGuide(SECTIONS[tabs.current()]) }, '?');
  const opened = () => help.setAttribute('aria-label', `Help: ${tabs.current()}`);
  tabs.list.addEventListener('click', opened);
  tabs.list.addEventListener('keydown', opened);
  d.append(el('div', { class: 'tabrow' }, tabs.list, help));
  if (!readable) d.append(el('p', { class: 'hint' }, 'Repair and Records are not available because this file cannot be read.'));
  d.append(tabs.panel);
  tabs.start();
  opened();
  if (focus) title.focus({ preventScroll: true });
}

async function runRepair(entry) {
  busy(`Repairing ${entry.file.name}…`);
  const t0 = performance.now();
  try {
    entry.res = await ask({ type: 'repair', id: entry.id, opts: entry.opts });
    entry.res.seconds = (performance.now() - t0) / 1000;
    entry.repairedWith = JSON.stringify(entry.opts);
    entry.bad = null;
    entry.exp = null;
    const s = entry.res.report.summary || {};
    say(entry.res.fatal ? 'Repair failed: the file cannot be recovered.' : `Repair finished: ${plural(s.errors ?? 0, 'error')}, ${plural(s.warnings ?? 0, 'warning')}.`);
  } catch (err) {
    entry.res = { exit: 2, fatal: String(err.message), pieces: 0, sizes: [], ext: 'stdf', report: { summary: {}, issues: [] }, seconds: 0 };
  } finally {
    busy('');
  }
  renderList();
}

// ---- Inspect -----------------------------------------------------------------------------------------------------
function table(caption, heads, rows, numeric = []) {
  const t = el('table', {}, el('caption', { class: 'sr' }, caption),
    el('thead', {}, el('tr', {}, ...heads.map((h, i) => el('th', { scope: 'col', class: numeric.includes(i) ? 'num' : '' }, h)))));
  const body = el('tbody');
  for (const r of rows.slice(0, 2000)) body.append(el('tr', {}, ...r.map((c, i) => (c instanceof Node ? el('td', { class: numeric.includes(i) ? 'num' : '' }, c) : el('td', { class: numeric.includes(i) ? 'num' : '' }, String(c))))));
  t.append(body);
  const wrap = el('div', { class: 'scroll', role: 'region', 'aria-label': caption, tabindex: '0' }, t);
  return rows.length > 2000 ? el('div', {}, wrap, el('p', { class: 'hint' }, `Showing the first 2,000 of ${num(rows.length)} rows. The JSON summary has all of them.`)) : wrap;
}

// "A", "A and B", "A, B and C".
const listing = (xs) => (xs.length < 2 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`);

function compare(stated, measured, differs) {
  if (stated == null) return el('span', {}, 'Not stated');
  return differs ? el('span', { class: 'differs' }, 'Differs') : el('span', { class: 'match' }, 'Match');
}

function inspectView(entry) {
  const { info, file } = entry;
  const w = el('div');
  const h = info.exit_code;
  const msg = h === 0 ? 'Clean: no defects found.' : h === 1 ? `Repairable: ${plural(info.errors, 'error')}, ${plural(info.warnings, 'warning')}.` : `Unreadable: ${info.fatal || 'the file cannot be read'}.`;
  const box = el('div', { class: `health h${h}` }, el('b', {}, msg));
  if (info.top_defects.length) {
    box.append(el('ul', {}, ...info.top_defects.map((x) => el('li', {}, `${num(x.count)} × ${x.record}: ${x.problem} (${x.spec})`))));
  }
  // Records most files hold that this one lacks, and which of them the repair can add from the file's own records.
  const usual = (info.files || []).flatMap((f) => f.usual_missing || []);
  const addable = [...new Set(usual.filter((u) => u.can_add).map((u) => u.record))];
  if (h === 0 && usual.length) box.append(el('p', { class: 'sub' }, 'Some records and values most files hold are missing. The file is valid without them; see below.'));
  const acts = el('div', { class: 'actions' });
  if (h === 1) acts.append(el('button', { type: 'button', class: 'primary', onclick: async () => { entry.show('Repair'); await runRepair(entry); entry.show('Repair'); } }, 'Repair this file'));
  if (addable.length && h !== 2) {
    acts.append(el('button', { type: 'button', class: h === 0 ? 'primary' : '', onclick: async () => {
      entry.opts.addSummaries = true;
      entry.show('Repair');
      await runRepair(entry);
      entry.show('Repair');
    } }, `${h === 1 ? 'Repair and add' : 'Add'} the ${listing(addable)}`));
  }
  if (h === 0) acts.append(el('button', { type: 'button', onclick: () => entry.show('Repair') }, 'Open the Repair tab'));
  const base = stem(file.name);
  acts.append(el('button', { type: 'button', onclick: () => save(new Blob([entry.text], { type: 'text/plain' }), base + '.summary.txt') }, 'Summary (text)'),
    el('button', { type: 'button', onclick: () => save(new Blob([JSON.stringify(info, null, 2)], { type: 'application/json' }), base + '.summary.json') }, 'Summary (JSON)'));
  box.append(acts);
  w.append(box);
  if (h === 2) return w;
  if (info.files.length > 1) w.append(el('div', { class: 'notice' }, `This input holds ${info.files.length} files joined end to end. Each is described below.`));
  info.files.forEach((f, k) => {
    const s = el('section', { 'aria-label': info.files.length > 1 ? `File ${k + 1} of ${info.files.length}` : 'Contents' });
    if (info.files.length > 1) s.append(el('h3', {}, `File ${k + 1} of ${info.files.length}`));
    const stat = (label, v) => el('div', {}, el('b', {}, String(v)), el('span', {}, label));
    const pct = f.parts ? ` (${((f.passed * 100) / f.parts).toFixed(1)}%)` : '';
    s.append(el('div', { class: 'summary' }, stat('parts', num(f.parts)), stat('good', num(f.passed) + pct), stat('failed', num(f.failed)),
      stat('wafers', num(f.wafers.length)), stat('tests', num(f.tests)), stat('records', num(f.records))));
    if (f.usual_missing?.length) {
      s.append(el('h3', {}, 'Usually present, missing here'),
        el('ul', { class: 'usual' }, ...f.usual_missing.map((u) => el('li', {}, u.note, u.can_add ? el('span', { class: 'can' }, ' Can be added.') : ''))),
        el('p', { class: 'hint' }, f.usual_missing.some((u) => u.can_add)
          ? 'The specification does not require these. The ones that can be added are counted from the parts and results in this file; nothing is made up. Use the button above, or the option on the Repair tab.'
          : 'The specification does not require these. The file holds no data to fill them in, so they cannot be added.'));
    }
    s.append(el('h3', {}, 'What the file states, and what was counted'),
      el('div', { class: 'narrow' }, table('Stated and counted totals', ['', 'Stated', 'Counted', 'Result'], [
        ['Parts', f.stated_parts == null ? '–' : num(f.stated_parts), num(f.parts), compare(f.stated_parts, f.parts, f.parts_differ)],
        ['Good parts', f.stated_good == null ? '–' : num(f.stated_good), num(f.passed), compare(f.stated_good, f.passed, f.good_differs)],
      ], [1, 2])),
      el('p', { class: 'hint' }, 'Stated totals come from the PCR. A part counts as good when its PRR says it passed.'));
    const kv = (pairs) => el('dl', { class: 'kv' }, ...pairs.flatMap(([k, v]) => [el('dt', {}, k), el('dd', {}, v || '–')]));
    s.append(el('h3', {}, 'Lot'), kv([['Lot', f.lot], ['Sublot', f.sublot], ['Part type', f.part_type], ['Job', f.job], ['Tester', f.tester], ['Node', f.node],
      ['Started', f.start ? when(f.start) + ' (tester local time)' : ''], ['Finished', f.finish ? when(f.finish) + ' (tester local time)' : ''],
      ['Heads and sites', `${f.heads} head(s), ${f.sites} site(s)`], ['Tests', `${num(f.tests)}, ${num(f.tests_with_limits)} with limits, ${num(f.tests_with_units)} with units`],
      ['Parts that ended abnormally', num(f.abnormal)], ['Parts with no pass/fail result', num(f.no_pass_fail)]]));
    if (f.wafers.length) {
      s.append(el('h3', {}, `Wafers (${num(f.wafers.length)})`), table('Wafers', ['Wafer', 'Head', 'Parts', 'Good', 'Stated parts', 'Started', 'Notes'],
        f.wafers.map((x) => [x.wafer || '–', x.head, num(x.parts), num(x.passed), x.stated_parts == null ? '–' : num(x.stated_parts), when(x.start),
          [x.unclosed ? 'No WRR' : '', x.parts_differ ? 'Part count differs' : '', x.good_differs ? 'Good count differs' : ''].filter(Boolean).join(', ')]), [1, 2, 3, 4]));
      if (f.parts_outside_wafers) s.append(el('p', { class: 'hint' }, `${num(f.parts_outside_wafers)} parts are outside any wafer.`));
    }
    for (const [name, rows] of [['Hard bins', f.hard_bins], ['Soft bins', f.soft_bins]]) {
      if (rows.length) s.append(el('h3', {}, `${name} (${num(rows.length)})`), table(name, ['Bin', 'Parts', 'Pass or fail', 'Name'], rows.map((b) => [b.number, num(b.parts), b.pass_fail || '–', b.name || '–']), [0, 1]));
    }
    const counts = Object.entries(f.record_counts).sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
    s.append(el('h3', {}, 'Records'), el('ul', { class: 'counts' }, ...counts.map(([k, v]) => el('li', {}, el('b', {}, k), num(v)))));
    w.append(s);
  });
  return w;
}

// ---- Export ------------------------------------------------------------------------------------------------------
const EXPORT_LIMIT = 1024 ** 3; // the CSV of all chosen tables together; above this the command-line program is the way
const TABLES = [
  ['parts', 'Parts', 'one row for each part'],
  ['results', 'Results', 'one row for each test result'],
  ['bins', 'Bins', 'one row for each bin'],
  ['wafers', 'Wafers', 'one row for each wafer'],
  ['lots', 'Lots', 'one row for each lot'],
];

// A CSV text as rows of cells (RFC 4180: quoted cells, doubled quotes, line breaks inside quotes).
function parseCsv(text) {
  const rows = [];
  let row = [], cell = '', q = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (q) {
      if (c === '"') { if (text[i + 1] === '"') { cell += '"'; i++; } else q = false; } else cell += c;
    } else if (c === '"') q = true;
    else if (c === ',') { row.push(cell); cell = ''; }
    else if (c === '\n') { row.push(cell.replace(/\r$/, '')); rows.push(row); row = []; cell = ''; }
    else cell += c;
  }
  if (cell || row.length) { row.push(cell); rows.push(row); }
  return rows;
}

// About how many rows a table will have, from what Inspect counted (the repair can add a few).
function roughRows(info, key) {
  const f = info.files || [];
  const sum = (g) => f.reduce((a, x) => a + g(x), 0);
  return { parts: sum((x) => x.parts), results: sum((x) => (x.record_counts.PTR || 0) + (x.record_counts.FTR || 0) + (x.record_counts.MPR || 0)),
    bins: sum((x) => x.hard_bins.length + x.soft_bins.length), wafers: sum((x) => x.wafers.length), lots: f.length }[key];
}

async function exportView(entry, panel, live) {
  if (!entry.res) { panel.append(el('p', { class: 'dim' }, 'Repairing the file with the default options first…')); await runRepair(entry); }
  if (!live()) return;
  panel.textContent = '';
  const { file, id } = entry;
  entry.expChoice ??= { parts: true, results: false, bins: true, wafers: true, lots: true };
  const choice = entry.expChoice;
  const w = el('div');
  w.append(el('p', { class: 'hint' }, entry.res.edited ? 'Using the repaired file with your edits.' : 'Using the repaired file. The options are on the Repair tab.'));
  const boxes = TABLES.map(([key, label, what]) => {
    const c = el('input', { type: 'checkbox' });
    c.checked = choice[key];
    c.addEventListener('change', () => { choice[key] = c.checked; go.disabled = !TABLES.some(([k]) => choice[k]); });
    const n = roughRows(entry.info, key);
    return el('label', { class: 'optrow' }, c, ` ${label}: ${what}`, el('span', { class: 'dim' }, ` (about ${num(n)} ${n === 1 ? 'row' : 'rows'})`));
  });
  const out = el('div');
  const go = el('button', { type: 'button', class: 'primary', onclick: async () => {
    const chosen = TABLES.map(([k]) => k).filter((k) => choice[k]);
    busy('Preparing the tables…');
    try {
      const m = await ask({ type: 'export', id, tables: chosen, maxBytes: EXPORT_LIMIT });
      entry.exp = m.tables;
    } catch (err) {
      entry.exp = null;
      out.textContent = '';
      out.append(el('div', { class: 'notice', role: 'alert' }, String(err.message)));
      busy('');
      return;
    }
    busy('');
    drawResult();
    say(`Tables ready: ${entry.exp.map((t) => `${t.name} ${plural(t.rows, 'row')}`).join(', ')}.`);
    out.querySelector('h3')?.focus();
  } }, 'Prepare tables');
  go.disabled = !TABLES.some(([k]) => choice[k]);
  w.append(el('fieldset', {}, el('legend', {}, 'Tables'), ...boxes,
    el('p', { class: 'hint' }, 'The tables are CSV files. Results are one row for each result. A row that holds a value the repair wrote has written_by_tool set to true, so a placeholder is never mistaken for a measurement. Times are the tester’s local time; no time zone is applied.')),
    el('div', { class: 'actions' }, go), out);
  panel.append(w);

  const drawResult = () => {
    out.textContent = '';
    if (!entry.exp) return;
    const tabs = entry.exp;
    out.append(el('h3', { tabindex: '-1' }, 'Tables'),
      table('Tables made', ['Table', 'Rows', 'Size', ''], tabs.map((t) => [t.name, num(t.rows), size(t.size), el('button', { type: 'button', class: 'small', 'aria-label': `Download ${t.name} as CSV`, onclick: () => downloadCsv(entry, t.name) }, 'Download CSV')]), [1, 2]));
    if (tabs.length > 1) out.append(el('div', { class: 'actions' }, el('button', { type: 'button', class: 'primary', onclick: () => downloadZip(entry, tabs) }, 'Download all (zip)')));
    const pick = el('select', { 'aria-label': 'Table to preview' }, ...tabs.map((t) => el('option', { value: t.name }, t.name)));
    const prev = el('div');
    const show = async () => {
      const { text } = await ask({ type: 'export-preview', id, table: pick.value, lines: 20 });
      const rows = parseCsv(text).filter((r) => r.length > 1 || r[0] !== '');
      const head = rows[0] || [];
      const mark = head.indexOf('written_by_tool');
      prev.textContent = '';
      prev.append(table(`First rows of ${pick.value}`, head, rows.slice(1).map((r) => r.map((c, i) => (i === mark && c === 'true' ? el('span', { class: 'mk' }, c) : c)))));
    };
    pick.addEventListener('change', show);
    out.append(el('h3', {}, 'Preview'), el('label', { class: 'optrow' }, 'Table ', pick), prev, el('p', { class: 'hint' }, `The first 20 rows. The downloads hold all of them. The page makes at most ${size(EXPORT_LIMIT)} of CSV; for more, use stdf-tools export on the command line.`));
    show();
  };
  drawResult();
}

async function downloadCsv(entry, tableName) {
  await download({ type: 'export-bytes', id: entry.id, table: tableName }, `${stem(entry.file.name)}.${tableName}.csv`, 'text/csv');
}

function downloadZip(entry, tabs) {
  return working('Building the zip file…', async () => {
    const out = [];
    for (const t of tabs) out.push({ name: `${stem(entry.file.name)}.${t.name}.csv`, bytes: (await ask({ type: 'export-bytes', id: entry.id, table: t.name })).bytes });
    save(zip(out), `${stem(entry.file.name)}.tables.zip`);
  });
}


// ---- Split and Merge -----------------------------------------------------------------------------------------------
const COMBINE_LIMIT = GB; // files held for splitting or merging together; above this the command-line program is the way

function madeTable(key, made, caption) {
  const rows = made.files.map((f, i) => [f.name, num(f.parts), num(f.wafers), size(f.size),
    el('button', { type: 'button', class: 'small', 'aria-label': `Download ${f.name}`, onclick: async () => {
      await download({ type: 'made-bytes', key, i }, f.name);
    } }, 'Download')]);
  return table(caption, ['File', 'Parts', 'Wafers', 'Size', ''], rows, [1, 2, 3]);
}

function downloadMade(key, made, zipName) {
  return working('Building the zip file…', async () => {
    const out = [];
    for (let i = 0; i < made.files.length; i++) out.push({ name: made.files[i].name, bytes: (await ask({ type: 'made-bytes', key, i })).bytes });
    save(zip(out), zipName);
  });
}

function notesList(notes) {
  return notes.length ? el('div', {}, el('h3', {}, 'What was rebuilt'), el('ul', {}, ...notes.map((n) => el('li', {}, n)))) : el('div');
}

function splitView(entry, panel) {
  const { id, file } = entry;
  entry.splitBy ??= 'wafer';
  const out = el('div');
  const by = el('div', { role: 'group', 'aria-labelledby': `split-by-${id}`, class: 'seg' });
  const draw = () => {
    by.textContent = '';
    for (const [k, label] of [['wafer', 'Wafer'], ['head', 'Head']]) {
      by.append(el('button', { type: 'button', 'aria-pressed': String(entry.splitBy === k), onclick: () => { entry.splitBy = k; entry.split = null; out.textContent = ''; draw(); } }, label));
    }
  };
  draw();
  const go = el('button', { type: 'button', class: 'primary', onclick: async () => {
    busy('Splitting…');
    out.textContent = '';
    try {
      await ask({ type: 'combine-add', id });
      entry.split = await ask({ type: 'split', id, by: entry.splitBy, to: '' });
    } catch (err) {
      busy('');
      out.append(el('div', { class: 'notice', role: 'alert' }, String(err.message)));
      return;
    }
    busy('');
    show();
    say(`${plural(entry.split.files.length, 'file')} ready.`);
    out.querySelector('h3')?.focus();
  } }, 'Split');
  const show = () => {
    out.textContent = '';
    const m = entry.split;
    if (!m) return;
    out.append(el('h3', { tabindex: '-1' }, `${plural(m.files.length, 'file')}`), madeTable(`split:${id}`, m, 'Files made by the split'));
    if (m.files.length > 1) out.append(el('div', { class: 'actions' }, el('button', { type: 'button', class: 'primary', onclick: () => downloadMade(`split:${id}`, m, `${stem(file.name)}.split.zip`) }, 'Download all (zip)')));
    out.append(el('p', { class: 'hint' }, 'Every file is complete and valid, with its own FAR, MIR and MRR.'), notesList(m.notes));
  };
  panel.append(el('p', { class: 'hint' }, 'Splits the file as repaired with the default options. Edits made on the Records tab are not used.'),
    el('fieldset', {}, el('legend', {}, 'Split'), el('div', { class: 'optrow' }, el('span', { id: `split-by-${id}` }, 'Split by '), by),
      el('p', { class: 'hint' }, 'A wafer file holds one wafer; a head file holds the parts tested by one test head. Files are named from the lot and the wafer, with characters that are unsafe in file names replaced.')),
    el('div', { class: 'actions' }, go), out);
  show();
}

// The Merge screen takes the place of the file's tabs; the file list stays.
const merge = { order: [], on: new Set(), check: null, result: null, name: '', to: '', open: false, token: 0 };

function openMerge() {
  const ready = [...files.values()].filter((e) => e.info && e.info.exit_code !== 2);
  merge.order = [...merge.order.filter((id) => files.has(id)), ...ready.map((e) => e.id).filter((id) => !merge.order.includes(id))];
  merge.on = new Set([...merge.on].filter((id) => files.has(id)));
  if (!merge.on.size) merge.on = new Set(merge.order);
  merge.check = null;
  merge.result = null;
  current = null;
  merge.open = true;
  renderList();
  drawMerge(true);
}

async function drawMerge(focus = false) {
  const d = $('detail');
  d.textContent = '';
  const title = el('h2', { tabindex: '-1' }, 'Merge files');
  const back = el('button', { type: 'button', class: 'bare', onclick: () => { select([...files.keys()][0]); $('merge-open').focus(); } }, 'Back to files');
  const help = el('button', { type: 'button', class: 'help-here', 'aria-label': 'Help: Merge', onclick: () => openGuide('merge') }, '?');
  d.append(el('div', { class: 'actions' }, back, help), title,
    el('p', { class: 'hint' }, 'Joins files of one lot into one complete file. The files are repaired with the default options first. Wafers are kept in the order below.'));
  const chosen = merge.order.filter((id) => merge.on.has(id));
  // 1. Choose and order
  const list = el('ul', { class: 'plain' });
  merge.order.forEach((id, i) => {
    const e = files.get(id);
    const c = el('input', { type: 'checkbox', 'aria-label': `Include ${e.file.name}` });
    c.checked = merge.on.has(id);
    c.addEventListener('change', () => { c.checked ? merge.on.add(id) : merge.on.delete(id); merge.result = null; merge.name = ''; drawMerge(); });
    const move = (to) => { const o = merge.order; [o[i], o[to]] = [o[to], o[i]]; merge.result = null; merge.name = ''; drawMerge(); };
    const up = el('button', { type: 'button', class: 'small', 'aria-label': `Move ${e.file.name} up`, onclick: () => move(i - 1) }, 'Move up');
    const dn = el('button', { type: 'button', class: 'small', 'aria-label': `Move ${e.file.name} down`, onclick: () => move(i + 1) }, 'Move down');
    up.disabled = i === 0;
    dn.disabled = i === merge.order.length - 1;
    list.append(el('li', { class: 'optrow' }, c, ` ${e.file.name} `, el('span', { class: 'dim' }, size(e.file.size)), ' ', up, ' ', dn));
  });
  d.append(el('fieldset', {}, el('legend', {}, 'Files, in the order of the wafers in the result'), list));
  const rest = el('div');
  d.append(rest);
  if (focus) title.focus({ preventScroll: true });
  if (chosen.length < 2) { rest.append(el('p', { class: 'hint' }, 'Choose two or more files.')); return; }
  const total = chosen.reduce((a, id) => a + files.get(id).file.size, 0);
  if (total > COMBINE_LIMIT) {
    rest.append(el('div', { class: 'notice', role: 'alert' }, `These files are ${size(total)} together. The page holds every part of every file to merge them, which needs far more memory than that. Use stdf-tools merge on the command line, or choose fewer files.`));
    return;
  }
  // 2. Check
  const token = (merge.token = (merge.token || 0) + 1);
  rest.append(el('p', { class: 'dim' }, 'Checking the files…'));
  let check;
  try {
    busy('Reading the files…');
    for (const id of chosen) await ask({ type: 'combine-add', id });
    check = (await ask({ type: 'merge-check', ids: chosen })).check;
  } catch (err) {
    busy('');
    rest.textContent = '';
    rest.append(el('div', { class: 'notice', role: 'alert' }, String(err.message)));
    return;
  }
  busy('');
  if (token !== merge.token) return;
  merge.check = check;
  rest.textContent = '';
  const mark = (differs, v) => (differs ? el('span', { class: 'differs' }, `${v || '(none)'} — Differs`) : (v || '(none)'));
  rest.append(el('h3', {}, 'Check'), table('Identity fields of each file', ['Field', ...check.names], check.rows.map((r) => [r.label, ...r.values.map((v) => mark(r.differs, v))])));
  if (check.blockers.length) rest.append(el('div', { class: 'notice', role: 'alert' }, el('b', {}, 'The files cannot be merged'), el('ul', {}, ...check.blockers.map((b) => el('li', {}, b))),
    el('p', {}, 'Merge never changes a lot name or combines two runs of one wafer. Take a file out of the list to go on.')));
  if (check.warnings.length) rest.append(el('div', { class: 'hint' }, el('ul', {}, ...check.warnings.map((b) => el('li', {}, b)))));
  // 3. Result details
  const nm = el('input', { type: 'text', value: merge.name || check.name, 'aria-label': 'File name of the result' });
  nm.addEventListener('input', () => { merge.name = nm.value; });
  const fmt = el('select', { 'aria-label': 'Format of the result' }, el('option', { value: '' }, 'Same as the first file'), el('option', { value: 'stdf' }, 'STDF'), el('option', { value: 'atdf' }, 'ATDF'));
  fmt.value = merge.to;
  fmt.addEventListener('change', () => { merge.to = fmt.value; });
  const go = el('button', { type: 'button', class: 'primary', onclick: async () => {
    busy('Merging…');
    try {
      merge.result = await ask({ type: 'merge', ids: chosen, to: merge.to, name: nm.value.trim() });
    } catch (err) {
      busy('');
      resultBox.textContent = '';
      resultBox.append(el('div', { class: 'notice', role: 'alert' }, String(err.message)));
      return;
    }
    busy('');
    showResult();
    say('Merge finished.');
    resultBox.querySelector('h3')?.focus();
  } }, 'Merge');
  go.disabled = check.blockers.length > 0;
  const resultBox = el('div');
  const showResult = () => {
    resultBox.textContent = '';
    if (!merge.result) return;
    resultBox.append(el('h3', { tabindex: '-1' }, 'Result'), madeTable('merge', merge.result, 'The merged file'), notesList(merge.result.notes));
  };
  rest.append(el('h3', {}, 'Result'), el('fieldset', {}, el('legend', {}, 'The merged file'),
    el('label', { class: 'optrow' }, 'Name ', nm), el('label', { class: 'optrow' }, 'Format ', fmt),
    el('p', { class: 'hint' }, `${num(check.parts)} parts on ${num(check.wafers)} ${check.wafers === 1 ? 'wafer' : 'wafers'} expected.`)),
    el('div', { class: 'actions' }, go), el('p', { class: 'hint' }, check.blockers.length ? 'Merge is not available because of the reasons above.' : 'The first file’s header is used, with the earliest start time. Counts and bin totals are rebuilt from the parts.'), resultBox);
  showResult();
}


// ---- Repair ------------------------------------------------------------------------------------------------------
function repairView(entry) {
  const w = el('div');
  const o = entry.opts;
  const check = (key, label) => {
    const c = el('input', { type: 'checkbox' });
    c.checked = o[key];
    c.addEventListener('change', () => { o[key] = c.checked; stale(); });
    return el('label', { class: 'optrow' }, c, ' ' + label);
  };
  const to = el('select', {}, el('option', { value: 'keep' }, 'Same as the input'), el('option', { value: 'stdf' }, 'STDF'), el('option', { value: 'atdf' }, 'ATDF'));
  to.value = o.to;
  to.addEventListener('change', () => { o.to = to.value; stale(); });
  const note = el('div', { class: 'notice stale', hidden: '' }, 'The options changed after the last repair. Repair again to use them.');
  // The button is only offered when a repair would change something: before the first one, or after an option changed.
  const stale = () => {
    const changed = !!entry.res && entry.repairedWith !== JSON.stringify(o);
    note.hidden = !changed;
    go.hidden = !!entry.res && !changed;
  };
  const result = el('div');
  const go = el('button', { type: 'button', class: 'primary', onclick: async () => {
    if (entry.res?.edited && !(await confirm('This file has edits. Repairing again removes them. Continue?'))) return;
    await runRepair(entry);
    draw();
    result.querySelector('h3')?.focus();
  } }, entry.res ? 'Repair again' : 'Repair');
  const goRow = el('div', { class: 'actions' }, go);
  w.append(el('fieldset', {}, el('legend', {}, 'Options'),
    el('label', { class: 'optrow' }, 'Output format ', to),
    check('synthesise', 'Add records the file is missing (FAR, MIR, PIR, PRR, WIR, WRR, PCR, MRR)'),
    check('dropUnclosed', 'Remove parts that never finished, instead of closing them'),
    check('dropUnknown', 'Remove records with unknown types'),
    check('addSummaries', 'Add summary records the file does not have (HBR, SBR, TSR), counted from its parts and results'),
    check('addAtr', 'Add an audit record (ATR) when the file changes'),
    el('p', { class: 'hint' }, 'The Records tab, and every later action, uses the file as repaired with these options.')),
    note, goRow, result);
  const draw = () => {
    result.textContent = '';
    go.textContent = entry.res ? 'Repair again' : 'Repair';
    if (entry.res) result.append(repairResult(entry));
    stale();
  };
  draw();
  return w;
}

const EXIT = ['No problems found', 'Repaired', 'Cannot be repaired'];

function repairResult(entry) {
  const { file, res, id } = entry;
  const s = res.report.summary || {};
  const w = el('div');
  // Summary records added because they were asked for: the file had no defect, but it did change.
  const added = res.report.issues.filter((i) => i.severity === 'info' && i.action === 'synthesised' && ['HBR', 'SBR', 'TSR'].includes(i.record) && !i.edit);
  const label = res.exit === 0 && added.length ? 'Records added' : EXIT[res.exit];
  w.append(el('h3', { tabindex: '-1' }, 'Result'), el('div', {}, el('span', { class: `badge b${res.exit}` }, label), `${res.report.format || ''} · ${res.seconds.toFixed(2)} s`));
  if (res.fatal) return (w.append(el('div', { class: 'notice' }, res.fatal)), w);
  if (added.length) {
    const what = listing(added.map((i) => i.problem.match(/(\d+ [A-Z]{3})/)?.[1] || i.record));
    w.append(el('div', { class: 'notice added' }, el('b', {}, `Added: ${what}. `),
      'They are counted from the parts and results in this file. Download the repaired file to keep them.'));
  }
  const stat = (label, v) => el('div', {}, el('b', {}, String(v ?? 0)), el('span', {}, label));
  w.append(el('div', { class: 'summary' }, stat('records read', s.records_read), stat('written', s.records_written),
    stat('repaired', s.records_repaired), stat('dropped', s.records_dropped), stat('added', s.records_synthesised),
    stat('errors', s.errors), stat('warnings', s.warnings)));
  if (res.pieces > 1) w.append(el('div', { class: 'notice' }, `This file held ${res.pieces} files joined end to end. They are split into ${res.pieces} separate files.`));
  const actions = el('div', { class: 'actions' });
  for (let p = 0; p < res.pieces; p++) {
    actions.append(el('button', { class: 'primary', type: 'button', onclick: async () => {
      const left = leftInFile(res, p);
      if (left.length) {
        const list = left.slice(0, 5).map((i) => `  ${i.record}${i.field ? ' ' + i.field : ''}: ${i.problem}`).join('\n');
        const more = left.length > 5 ? `\n  and ${left.length - 5} more` : '';
        const what = left.length === 1 ? 'one value that breaks' : `${left.length} values that break`;
        if (!(await confirm(`This file still has ${what} the specification:\n\n${list}${more}\n\nThe tool could not repair these, because the specification does not say what the right value is. Download the file anyway?`))) return;
      }
      await download({ type: 'piece', id, piece: p }, outName(file.name, res, p));
    } }, res.pieces > 1 ? `Download file ${p + 1}` : 'Download repaired file'));
  }
  actions.append(el('button', { type: 'button', onclick: async () => {
    const { text } = await ask({ type: 'text', id });
    save(new Blob([text], { type: 'text/plain' }), stem(file.name) + '.report.txt');
  } }, 'Report (text)'), el('button', { type: 'button', onclick: () => save(new Blob([JSON.stringify(res.report, null, 2)], { type: 'application/json' }), stem(file.name) + '.report.json') }, 'Report (JSON)'));
  if (res.edited) {
    actions.append(el('button', { type: 'button', onclick: async () => {
      if (!(await confirm('Undo every edit and go back to the repaired file?'))) return;
      entry.bad = null;
      entry.exp = null;
      await working('Reverting the edits…', async () => Object.assign(res, await ask({ type: 'revert', id })));
      select(id, 'Records', false);
    } }, 'Revert all edits'));
  }
  w.append(actions);
  if (res.edited) w.append(el('div', { class: 'notice edited' }, 'This file has edits. The counts above are for the edited file; the report lists the original findings, then every edit.'));
  const sub = tabset('Repair result', ['Issues', 'Report'], 'Issues', `r${id}`, (name, panel) => {
    if (name === 'Issues') panel.append(issuesView(res, (p, i, field) => { entry.q = { kind: '', text: '' }; entry.pos = { piece: p, from: Math.floor(i / 50) * 50 }; entry.focus = { piece: p, index: i, field }; entry.show('Records'); }));
    else panel.append(reportView(id, res));
  });
  w.append(sub.list, sub.panel);
  sub.start();
  return w;
}

function issuesView(res, goto) {
  const issues = res.report.issues;
  const anyEdit = issues.some((i) => i.edit);
  if (!issues.length) return el('p', {}, 'No problems were found.');
  const wrap = el('div');
  const sev = el('select', { 'aria-label': 'Severity' }, ...[['all', 'All severities'], ['error', 'Errors'], ['warning', 'Warnings'], ['info', 'Information']].map(([v, t]) => el('option', { value: v }, t)));
  const q = el('input', { type: 'search', class: 'find', placeholder: 'Search issues', 'aria-label': 'Search issues' });
  const count = el('span', { class: 'dim' });
  const tb = el('tbody');
  const draw = () => {
    tb.textContent = '';
    const t = q.value.toLowerCase();
    const rows = issues.filter((i) => (sev.value === 'all' || i.severity === sev.value) && (!t || JSON.stringify(i).toLowerCase().includes(t)));
    count.textContent = `${rows.length} of ${issues.length}`;
    for (const i of rows.slice(0, 1000)) {
      tb.append(el('tr', {}, el('td', { class: `sev-${i.severity}` }, i.severity), el('td', { class: 'mono' }, i.at == null ? '–' : String(i.at) + (anyEdit && !i.edit ? ' (original)' : '')),
        el('td', {}, i.piece == null ? i.record + (i.field ? ' · ' + i.field : '') : el('button', { type: 'button', class: 'link', title: 'Show this record', onclick: () => goto(i.piece, i.index, i.field) }, `${i.record}${i.field ? ' · ' + i.field : ''} #${i.index + 1}`)), el('td', { class: 'spec' }, i.spec),
        el('td', {}, i.problem + (i.detail ? ` (${i.detail})` : '')), el('td', {}, i.action)));
    }
    if (rows.length > 1000) tb.append(el('tr', {}, el('td', { colspan: '6', class: 'dim' }, `Showing the first 1000. Narrow the search, or download the report for all ${rows.length}.`)));
  };
  sev.addEventListener('change', draw);
  q.addEventListener('input', draw);
  wrap.append(el('div', { class: 'filters' }, sev, q, count),
    el('div', { class: 'scroll tall', role: 'region', 'aria-label': 'Issues', tabindex: '0' },
      el('table', { class: 'issues' }, el('thead', {}, el('tr', {}, ...['Severity', 'At', 'Record · field', 'Spec', 'Problem', 'Action'].map((h) => el('th', { scope: 'col' }, h)))), tb)));
  draw();
  return wrap;
}

function reportView(id, res) {
  const wrap = el('div');
  const pre = el('pre');
  pre.tabIndex = 0;
  const kind = el('select', { 'aria-label': 'Report format' }, el('option', { value: 'text' }, 'Text'), el('option', { value: 'json' }, 'JSON'));
  const status = el('span', { class: 'dim', role: 'status' });
  const cache = {};
  const get = async () => {
    if (kind.value === 'json') return (cache.json ??= JSON.stringify(res.report, null, 2));
    return (cache.text ??= (await ask({ type: 'text', id })).text);
  };
  const show = async () => { status.textContent = ''; pre.textContent = await get(); };
  const copy = el('button', { type: 'button', onclick: async () => {
    try {
      await navigator.clipboard.writeText(await get());
      status.textContent = 'Copied.';
    } catch {
      const r = document.createRange();
      r.selectNodeContents(pre);
      getSelection().removeAllRanges();
      getSelection().addRange(r);
      status.textContent = 'Selected. Press Ctrl+C (or Cmd+C) to copy.';
    }
  } }, 'Copy');
  kind.onchange = show;
  wrap.append(el('div', { class: 'pager' }, kind, copy, status), pre);
  show();
  return wrap;
}

// ---- records and the editor -------------------------------------------------------------------------------------
const EDIT_LIMIT = 200 * 1024 * 1024;
const esc = (t) => t.replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replace(/\t/g, '\\t');

// Make one change at once: it is checked, applied and the file is checked again. Shows what was refused, if anything.
async function applyNow(entry, id, piece, line, onError) {
  busy('Applying the edit…');
  try {
    Object.assign(entry.res, await ask({ type: 'apply', id, piece, edits: line, opts: entry.opts }));
    entry.scroll = window.scrollY;
    entry.bad = null; // positions may have moved
    entry.exp = null;
    select(id, 'Records', false);
  } catch (err) {
    onError(String(err.message).split('\n').map((l) => {
      const [i, f, m] = l.split('\t');
      return m === undefined ? l : `Record ${Number(i) + 1}${f ? ' · ' + f : ''}: ${m}`;
    }).join('\n'));
  } finally {
    busy('');
  }
}

function recordsView(id, entry) {
  const res = entry.res;
  const wrap = el('div');
  if (!res.pieces) return el('p', {}, 'There are no records to show.');
  let piece = entry.pos?.piece ?? 0, from = entry.pos?.from ?? 0;
  const PAGE = 50;
  const list = el('div');
  const hide = el('input', { type: 'checkbox', id: 'hide-missing' });
  hide.checked = hideMissing;
  hide.onchange = () => { hideMissing = hide.checked; keepPlace(); load(); };
  const info = el('span');
  const prev = el('button', { type: 'button' }, 'Previous');
  const next = el('button', { type: 'button' }, 'Next');
  const jump = el('input', { type: 'number', min: '1', class: 'jump', 'aria-label': 'Go to record number' });
  const sel = res.pieces > 1 ? el('select', { 'aria-label': 'File' }, ...Array.from({ length: res.pieces }, (_, i) => el('option', { value: i }, `File ${i + 1}`))) : null;
  if (sel) sel.value = String(piece);

  const tooBig = (res.sizes || []).some((n) => n > EDIT_LIMIT);
  const editBox = el('input', { type: 'checkbox', id: 'edit-mode' });
  editBox.checked = entry.editing && !tooBig;
  editBox.disabled = tooBig;
  editBox.onchange = () => { entry.editing = editBox.checked; keepPlace(); load(); };
  const editLabel = el('label', {}, editBox, ' Edit');
  if (tooBig) editLabel.title = 'Files over 200 MB can be viewed but not edited here.';

  const errs = el('div', { class: 'notice', role: 'alert', hidden: '' });
  const fail = (text) => {
    errs.hidden = false;
    errs.textContent = '';
    errs.append(el('b', {}, 'The change was not made. '), ...text.split('\n').map((l) => el('div', {}, l)));
    errs.scrollIntoView({ block: 'nearest' });
  };
  const ctx = {
    get editing() { return entry.editing && !tooBig; },
    get piece() { return piece; },
    entry, id, fail,
  };
  let seq = 0;
  // Before the list is drawn again, note which record is at the top of the window and how far down it is.
  let anchor = null;
  const keepPlace = () => {
    const bar = document.querySelector('.bar')?.getBoundingClientRect().bottom ?? 0;
    for (const c of list.children) {
      const b = c.getBoundingClientRect();
      if (b.bottom > bar) { anchor = { i: c.dataset.i, top: b.top }; break; }
    }
  };
  const load = async () => {
    const mine = ++seq;
    const on = searching();
    info.textContent = on ? 'Searching…' : 'Loading…';
    prev.disabled = next.disabled = true;
    const res = on ? await ask({ type: 'found', id, piece, kind: q.kind, text: q.text, from, count: PAGE, edit: ctx.editing })
      : await ask({ type: 'records', id, piece, from, count: PAGE, edit: ctx.editing });
    if (mine !== seq) return; // a newer request has been made since
    const { data } = res;
    entry.pos = { piece, from };
    list.textContent = '';
    const more = on && res.capped ? '+' : '';
    info.textContent = on
      ? (data.total ? `Matches ${from + 1}–${Math.min(from + PAGE, data.total)} of ${data.total.toLocaleString('en-GB')}${more}` : 'No records match')
      : `Records ${data.total ? from + 1 : 0}–${Math.min(from + PAGE, data.total)} of ${data.total}`;
    prev.disabled = from <= 0;
    next.disabled = from + PAGE >= data.total;
    ctx.inSearch = on;
    for (const r of data.records) list.append(recordView(r, ctx));
    if (on && q.text.trim()) highlight(list, q.text);
    // The field an issue is about stays outlined while the view is drawn again, for instance when Edit is switched.
    if (entry.bad && entry.bad.piece === piece && !entry.focus) {
      const c = list.querySelector(`[data-i="${entry.bad.index}"]`);
      const s = c && [...c.querySelectorAll('.fields > span')].find((x) => x.dataset.f === entry.bad.field);
      if (s) s.classList.add('bad');
    }
    if (entry.focus) {
      const f = entry.focus;
      entry.focus = null;
      entry.bad = f.field ? f : null;
      const card = list.querySelector(`[data-i="${f.index}"]`);
      if (card) {
        card.classList.add('flash');
        // The field the issue is about is outlined, and the page is scrolled so that it is in view.
        const cell = f.field ? [...card.querySelectorAll('.fields > span')].find((s) => s.dataset.f === f.field) : null;
        if (cell) cell.classList.add('bad');
        (cell || card).scrollIntoView({ block: 'center' });
      }
    }
    if (anchor) {
      const c = list.querySelector(`[data-i="${anchor.i}"]`);
      if (c) window.scrollBy(0, c.getBoundingClientRect().top - anchor.top);
      anchor = null;
    }
    if (entry.scroll != null) { window.scrollTo(0, entry.scroll); entry.scroll = null; }
  };
  prev.onclick = () => { from = Math.max(0, from - PAGE); load(); };
  next.onclick = () => { from += PAGE; load(); };
  jump.onchange = () => { from = Math.max(0, (parseInt(jump.value, 10) || 1) - 1); load(); };
  if (sel) sel.onchange = () => { piece = +sel.value; from = 0; loadTypes(); load(); };
  // Search: a record type and text. The text matches field names and values; FIELD=text matches only that field.
  const q = entry.q || (entry.q = { kind: '', text: '' });
  const kindSel = el('select', { 'aria-label': 'Record type' }, el('option', { value: '' }, 'All records'));
  const finder = el('input', { type: 'search', class: 'find', placeholder: 'Find in records, or FIELD=value', 'aria-label': 'Find in records', value: q.text });
  const clear = el('button', { type: 'button', class: 'small' }, 'Clear search');
  const loadTypes = async () => {
    const { data } = await ask({ type: 'types', id, piece });
    kindSel.textContent = '';
    kindSel.append(el('option', { value: '' }, 'All records'), ...data.map(([n, c]) => el('option', { value: n }, `${n} (${c.toLocaleString('en-GB')})`)));
    if (![...kindSel.options].some((o) => o.value === q.kind)) q.kind = '';
    kindSel.value = q.kind;
  };
  const searching = () => !!(q.kind || q.text.trim());
  const search = () => { q.kind = kindSel.value; q.text = finder.value; from = 0; clear.hidden = !searching(); load(); };
  let timer = 0;
  kindSel.onchange = search;
  finder.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(search, 300); });
  finder.addEventListener('keydown', (e) => { if (e.key === 'Enter') { clearTimeout(timer); search(); } else if (e.key === 'Escape' && finder.value) { finder.value = ''; search(); } });
  clear.onclick = () => { finder.value = ''; kindSel.value = ''; search(); };
  clear.hidden = !searching();
  wrap.append(el('p', { class: 'hint legend' }, 'Showing the repaired file. Key: ', el('span', { class: 'mk' }, 'written by the tool'),
    ' (the note says what it is; a placeholder is not a measurement), ', el('span', { class: 'mk me' }, 'changed by you'), '.'),
    el('div', { class: 'bar' },
      el('div', { class: 'pager' }, ...(sel ? [sel] : []), prev, next, info, el('span', { class: 'grow' }), editLabel, el('label', {}, hide, ' Hide missing fields'), el('label', {}, 'Go to ', jump)),
      el('div', { class: 'pager' }, kindSel, finder, clear)),
    errs, list);
  loadTypes();
  load();
  return wrap;
}

// Wrap each match of the search text in <mark>, in the field names and values of the records shown.
function highlight(root, text) {
  const t = text.includes('=') && !/\s/.test(text.split('=')[0]) ? text.split('=').slice(1).join('=').trim() : text.trim();
  if (!t) return;
  const low = t.toLowerCase();
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.parentElement.closest('.fields') && !n.parentElement.closest('button, input') && n.nodeValue.toLowerCase().includes(low) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT) });
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  for (const n of nodes) {
    const s = n.nodeValue, l = s.toLowerCase(), frag = document.createDocumentFragment();
    let i = 0, j;
    while ((j = l.indexOf(low, i)) >= 0) {
      frag.append(s.slice(i, j), el('mark', {}, s.slice(j, j + low.length)));
      i = j + low.length;
    }
    frag.append(s.slice(i));
    n.replaceWith(frag);
  }
}

function recordView(r, ctx) {
  const head = el('div', { class: 'head' }, el('span', { class: 'name' }, r.name), el('span', { class: 'meta' }, `#${r.i + 1}`),
    r.synth ? el('span', { class: 'mk' }, 'added by the tool') : '', r.mark ? el('span', { class: 'mk' }, r.mark) : '');
  const card = el('div', { class: 'rec', 'data-i': String(r.i) }, head);
  if (ctx.editing) {
    const b = el('button', { type: 'button', class: 'small' }, 'Delete record');
    b.onclick = () => applyNow(ctx.entry, ctx.id, ctx.piece, `${r.i}\tdelete\t\t`, ctx.fail);
    head.append(el('span', { class: 'grow' }), b);
  }
  if (ctx.inSearch) {
    const where = el('button', { type: 'button', class: 'small', title: 'Clear the search and show this record among the others' }, 'Show in context');
    where.onclick = () => { const e = ctx.entry; e.q = { kind: '', text: '' }; e.pos = { piece: ctx.piece, from: Math.floor(r.i / 50) * 50 }; e.focus = { piece: ctx.piece, index: r.i }; select(ctx.id, 'Records'); };
    head.append(...(ctx.editing ? [] : [el('span', { class: 'grow' })]), where);
  }
  if (r.raw) { card.append(el('div', { class: 'dim' }, r.raw)); return card; }
  const fields = el('div', { class: 'fields' });
  for (const f of r.fields || []) {
    if (hideMissing && (f.omitted || f.missing)) continue;
    fields.append(fieldCell(r, f, ctx, card));
  }
  card.append(fields);
  return card;
}

function fieldCell(r, f, ctx, card) {
  const plain = f.omitted ? el('span', { class: 'dim' }, 'not present') : f.missing ? el('span', { class: 'dim' }, 'missing') : f.t ? el('span', { class: 'mono', title: `${f.v} seconds since 1 January 1970, in the tester's local time` }, f.t, el('span', { class: 'dim' }, ` (${f.v})`)) : el('span', { class: 'mono' }, f.v, ...(f.d ? [el('span', { class: 'dim' }, ` (${f.d})`)] : []));
  const cell = el('span', { title: `${f.n}${f.mark ? ' – ' + f.mark : ''}`, 'data-f': f.n }, el('i', {}, f.n + ' '));
  if (f.mark) cell.append(el('span', { class: 'mk' + (f.mark.startsWith('edited') ? ' me' : '') }, plain, ` (${f.mark})`));
  else cell.append(plain);
  if (!ctx.editing) return cell;
  if (f.ro) {
    cell.title = `${f.n}: ${f.ro}`;
    cell.classList.add('ro');
    return cell;
  }
  const edit = el('button', { type: 'button', class: 'pencil', 'aria-label': `Edit ${f.n}` }, '✎');
  edit.onclick = () => openEditor(cell, r, f, ctx);
  cell.append(' ', edit);
  return cell;
}

function openEditor(cell, r, f, ctx) {
  const input = el('input', { type: 'text', value: f.missing || f.omitted ? '' : (f.t || f.v), 'aria-label': `New value for ${f.n}`, class: 'edit-in' });
  const hint = el('div', { class: 'hint' }, f.h || '');
  const err = el('div', { class: 'err', role: 'alert' });
  const buttons = el('div', { class: 'row' });
  const send = async (kind) => {
    err.textContent = '';
    for (const b of buttons.children) b.disabled = true;
    const out = await ask({ type: 'validate', id: ctx.id, piece: ctx.piece, index: r.i, field: f.n, kind, text: input.value }).catch((e) => ({ ok: false, error: e.message }));
    if (!out.ok) {
      err.textContent = out.error;
      for (const b of buttons.children) b.disabled = false;
      input.focus();
      return;
    }
    await applyNow(ctx.entry, ctx.id, ctx.piece, `${r.i}\t${kind}\t${f.n}\t${esc(input.value)}`, (m) => {
      err.textContent = m;
      for (const b of buttons.children) b.disabled = false;
    });
  };
  const cancel = () => box.replaceWith(cell);
  buttons.append(
    el('button', { type: 'button', class: 'primary small', onclick: () => send('set') }, 'Save'),
    ...(f.opt ? [el('button', { type: 'button', class: 'small', onclick: () => send('missing') }, 'Set to missing')] : []),
    el('button', { type: 'button', class: 'small', onclick: cancel }, 'Cancel'));
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); send('set'); } else if (e.key === 'Escape') cancel(); });
  // A flag byte: one tick box per bit, named as in the specification. The text box and the tick boxes follow each other.
  let ticks = null;
  if (f.bits) {
    const num = (t) => { const s = t.trim(); const n = /^0x/i.test(s) ? parseInt(s.slice(2), 16) : /^\d+$/.test(s) ? parseInt(s, 10) : NaN; return n >= 0 && n <= 255 ? n : null; };
    const boxes = f.bits.map(([bit, text, fixed]) => {
      const cb = el('input', { type: 'checkbox', 'aria-label': `Bit ${bit}: ${fixed == null ? text : 'reserved'}` });
      if (fixed != null) { cb.disabled = true; cb.checked = fixed === 1; }
      return { bit, cb, fixed, label: el('label', { class: fixed != null ? 'dim' : '' }, cb, ` bit ${bit}: ${fixed == null ? text : `reserved, must be ${fixed}`}`) };
    });
    const toBoxes = () => {
      const n = num(input.value) ?? 0;
      for (const b of boxes) b.cb.checked = b.fixed != null ? b.fixed === 1 : !!(n & (1 << b.bit));
    };
    const toText = () => { input.value = '0x' + boxes.reduce((n, b) => n | (b.cb.checked ? 1 << b.bit : 0), 0).toString(16).toUpperCase().padStart(2, '0'); };
    for (const b of boxes) if (b.fixed == null) b.cb.onchange = toText;
    input.addEventListener('input', toBoxes);
    toBoxes();
    ticks = el('div', { class: 'bits' }, ...boxes.map((b) => b.label));
  }
  const box = el('div', { class: 'editor' }, el('div', {}, el('b', {}, f.n)), ...(ticks ? [ticks] : []), input, hint, err, buttons);
  cell.replaceWith(box);
  input.focus();
  input.select();
}

const unsaved = () => [...files.values()].some((x) => x.res?.edited);
window.addEventListener('beforeunload', (e) => {
  if (unsaved()) { e.preventDefault(); e.returnValue = ''; }
});
// Closing the desktop window does not raise `beforeunload`.
desktop?.window.getCurrentWindow().onCloseRequested(async (e) => {
  if (unsaved() && !(await confirm('Some files have edits that are not saved. Close and lose them?'))) e.preventDefault();
});

function originalView(file) {
  const wrap = el('div');
  let off = 0;
  const STEP = 4096;
  const pre = el('pre');
  const info = el('span');
  const prev = el('button', { type: 'button' }, 'Previous');
  const next = el('button', { type: 'button' }, 'Next');
  const load = async () => {
    const buf = new Uint8Array(await file.slice(off, off + STEP).arrayBuffer());
    const text = buf.every((b) => b === 9 || b === 10 || b === 13 || (b >= 32 && b < 127));
    pre.textContent = text ? new TextDecoder().decode(buf) : hex(buf, off);
    info.textContent = `Bytes ${off.toLocaleString('en-GB')}–${(off + buf.length).toLocaleString('en-GB')} of ${file.size.toLocaleString('en-GB')} (${text ? 'text' : 'hexadecimal'})`;
    prev.disabled = off <= 0;
    next.disabled = off + STEP >= file.size;
  };
  prev.onclick = () => { off = Math.max(0, off - STEP); load(); };
  next.onclick = () => { off += STEP; load(); };
  wrap.append(el('p', { class: 'hint' }, 'The file as you gave it, before any repair.'), el('div', { class: 'pager' }, prev, next, info), pre);
  load();
  return wrap;
}

function hex(buf, base) {
  const lines = [];
  for (let i = 0; i < buf.length; i += 16) {
    const row = buf.subarray(i, i + 16);
    const h = [...row].map((b) => b.toString(16).padStart(2, '0')).join(' ').padEnd(47);
    const a = [...row].map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : '.')).join('');
    lines.push(`${(base + i).toString(16).padStart(8, '0')}  ${h}  ${a}`);
  }
  return lines.join('\n');
}
