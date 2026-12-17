import { zip } from './zip.js';
import { initTheme } from './theme.js';
import { picker } from './picker.js';
import { createEngine, pathFile } from './engine.js';
import { initHelp } from './help.js';
import * as log from './log.js';

const $ = (id) => document.getElementById(id);
initTheme($('theme'));
picker($('theme'));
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
let hideMissing = true;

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
  if ([...files.values()].some((x) => x.res?.edited) && !(await confirm('Some files have edits that are not saved. Remove them all and lose the edits?'))) return;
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
      // A damaged file is repaired as it is opened: the result is a copy, so nothing of the person's is changed.
      // So is one that holds several files joined end to end, which the repair separates.
      if (m.info.exit_code === 1 || (m.info.exit_code === 0 && joinedCount(m.info) > 1)) await runRepair(entry);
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
    const st = status(e);
    const b = el('button', { type: 'button', 'aria-current': String(id === current) },
      el('span', { class: st.cls }, st.label),
      el('span', { class: 'name' }, e.file.name), el('small', {}, size(e.file.size)));
    b.addEventListener('click', () => { if (e.info) select(id); });
    const rm = el('button', { type: 'button', class: 'bare small', 'aria-label': `Remove ${e.file.name}`, title: 'Remove', onclick: () => remove(id) }, '×');
    ul.append(el('li', { class: 'file' }, b, rm));
  }
  const pieces = [...files.values()].reduce((a, x) => a + (x.res ? x.res.pieces : 0), 0);
  $('zip').hidden = pieces < 2 || files.size < 2;
  $('merge-open').disabled = [...files.values()].filter((e) => e.info && e.info.exit_code !== 2).length < 2;
  $('merge-why').hidden = !$('merge-open').disabled || files.size < 2;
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
// Whether the repaired file differs from the file as given: something in it was done other than noting or leaving.
function changed(res) {
  return !!res && !res.fatal && (res.edited || res.report.issues.some((x) => x.action !== 'left as it is' && x.action !== 'noted'));
}

// Problems that are still in the repaired file, because the specification does not say what the right value is.
function stillWrong(res) {
  if (!res || res.fatal) return [];
  return res.report.issues.filter((x) => x.action === 'left as it is' && x.severity !== 'info' && (!res.edited || x.edit));
}

// How many complete files the input holds, joined end to end.
const joinedCount = (info) => info?.files?.length || 0;

// What the file list and the file's header say about the file as it stands now.
function status(entry) {
  const { info, res } = entry;
  if (!info) return { label: 'Reading', cls: 'badge' };
  if (info.exit_code === 2) return { label: HEALTH[2], cls: 'badge b2' };
  if (res?.fatal) return { label: 'Cannot be repaired', cls: 'badge b2' };
  if (res?.edited) return { label: 'Edited', cls: 'badge b0' };
  if (joinedCount(info) > 1) return { label: `${joinedCount(info)} files joined`, cls: 'badge b1' };
  if (stillWrong(res).length) return { label: 'Not fully repaired', cls: 'badge b1' };
  if (changed(res)) return { label: 'Repaired', cls: 'badge b0' };
  const h = res && !res.fatal ? 0 : info.exit_code;
  return { label: HEALTH[h], cls: `badge b${h}` };
}

// Download one of the repaired files, after saying what could not be put right in it.
async function downloadPiece(entry, p) {
  const { file, res, id } = entry;
  const left = leftInFile(res, p);
  if (left.length) {
    const list = left.slice(0, 5).map((i) => `  ${i.record}${i.field ? ' ' + i.field : ''}: ${i.problem}`).join('\n');
    const more = left.length > 5 ? `\n  and ${left.length - 5} more` : '';
    const what = left.length === 1 ? 'one value that breaks' : `${left.length} values that break`;
    if (!(await confirm(`This file still has ${what} the specification:\n\n${list}${more}\n\nThe tool could not repair these, because the specification does not say what the right value is. Download the file anyway?`))) return;
  }
  await download({ type: 'piece', id, piece: p }, outName(file.name, res, p));
}

// The separated files of a joined input, together.
function downloadSeparate(entry) {
  const { file, res, id } = entry;
  return working('Building the zip file…', async () => {
    const out = [];
    for (let p = 0; p < res.pieces; p++) out.push({ name: outName(file.name, res, p), bytes: (await ask({ type: 'piece', id, piece: p })).bytes });
    await save(zip(out), `${stem(file.name)}.separated.zip`);
  });
}

// The name and state of the file, and the download of its repaired copy when that differs from the file given.
function fileHead(entry) {
  const { file, info, res } = entry;
  const st = status(entry);
  const title = el('h2', { tabindex: '-1' }, file.name);
  const head = el('div', { class: 'filehead' }, el('div', {}, title,
    el('div', {}, el('span', { class: st.cls }, st.label), `${info.format || ''} · ${size(file.size)}`)));
  if (res?.pieces > 1 && !res.fatal) {
    head.append(el('button', { type: 'button', class: 'primary', onclick: () => downloadSeparate(entry) }, `Download ${res.pieces} files (zip)`),
      el('p', { class: 'filenote' }, `This file is ${res.pieces} complete files joined end to end. They have been separated.`));
  } else if (changed(res)) {
    head.append(el('button', { type: 'button', class: 'primary', onclick: () => downloadPiece(entry, 0) }, 'Download repaired file'));
  }
  return head;
}

function select(id, tab = 'Overview', focus = true) {
  current = id;
  merge.open = false;
  renderList();
  const entry = files.get(id);
  const { file, info } = entry;
  const d = $('detail');
  d.textContent = '';
  let head = fileHead(entry);
  d.append(head);
  entry.drawHead = () => { const next = fileHead(entry); head.replaceWith(next); head = next; };
  const readable = info.exit_code !== 2;
  const names = readable ? ['Overview', 'Problems', 'Records', 'Export', 'Report'] : ['Overview', 'Records', 'Report'];
  const tabs = tabset('Views of this file', names, names.includes(tab) ? tab : 'Overview', `f${id}`, (name, panel, live) => {
    if (name === 'Overview') panel.append(inspectView(entry));
    else if (name === 'Problems') panel.append(repairView(entry));
    else if (name === 'Records') recordsTab(entry, panel, live);
    else if (name === 'Export') afterRepair(entry, panel, live, () => exportView(entry, panel));
    else if (name === 'Report') reportTab(entry, panel, live);
  });
  entry.show = (name) => tabs.open(name);
  d.append(tabs.list);
  if (!readable) d.append(el('p', { class: 'hint' }, 'This file cannot be read, so it cannot be repaired or exported.'));
  d.append(tabs.panel);
  tabs.start();
  if (focus) head.querySelector('h2').focus({ preventScroll: true });
}

// The tabs that work on the repaired file make it first, with the chosen options, if it is not there yet.
async function afterRepair(entry, panel, live, draw) {
  if (!entry.res) {
    panel.append(el('p', { class: 'dim' }, 'Preparing the file…'));
    await runRepair(entry);
  }
  if (!live()) return;
  panel.textContent = '';
  draw();
}

// Two or more choices shown side by side, one of them pressed.
function segmented(label, choices, value, onChange) {
  const g = el('div', { role: 'group', 'aria-label': label, class: 'seg' });
  for (const [k, text] of choices) {
    g.append(el('button', { type: 'button', 'aria-pressed': String(k === value), onclick: (e) => {
      for (const b of g.children) b.setAttribute('aria-pressed', String(b === e.currentTarget));
      onChange(k);
    } }, text));
  }
  return g;
}

function recordsTab(entry, panel, live) {
  if (entry.info.exit_code === 2) { panel.append(originalView(entry.file)); return; }
  const body = el('div');
  const show = () => {
    body.textContent = '';
    if (entry.original) { body.append(originalView(entry.file)); return; }
    const mine = el('div');
    body.append(mine);
    afterRepair(entry, mine, () => live() && mine.isConnected, () => mine.append(recordsView(entry.id, entry)));
  };
  panel.append(segmented('Which file to show', [[false, 'Current file'], [true, 'Original file']], !!entry.original, (v) => { entry.original = v; show(); }), body);
  show();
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
  if (current === entry.id) entry.drawHead?.();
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

function inspectView(entry) {
  const { info } = entry;
  const w = el('div');
  const h = info.exit_code;
  const msg = h === 0 ? 'No defects found.' : h === 1 ? `${[info.errors ? plural(info.errors, 'error') : '', info.warnings ? plural(info.warnings, 'warning') : ''].filter(Boolean).join(' and ')} found in your file.` : `Unreadable: ${info.fatal || 'the file cannot be read'}.`;
  const box = el('div', { class: `health h${h}` }, el('b', {}, msg));
  if (h === 1) box.append(' ', el('button', { type: 'button', class: 'link', onclick: () => entry.show('Problems') }, 'See what was done'));
  w.append(box);
  if (h === 2) return w;
  if (changed(entry.res)) w.append(el('p', { class: 'hint' }, 'The details below describe the original file.'));
  if (info.files.length > 1) w.append(el('div', { class: 'notice' }, 'Each of the joined files is described below.'));
  info.files.forEach((f, k) => {
    const s = el('section', { 'aria-label': info.files.length > 1 ? `File ${k + 1} of ${info.files.length}` : 'Contents' });
    if (info.files.length > 1) s.append(el('h3', {}, `File ${k + 1} of ${info.files.length}`));
    // A count the file states differently is said on its card.
    const stat = (label, v, stated) => el('div', {}, el('b', {}, String(v)), el('span', {}, label), ...(stated == null ? [] : [el('span', { class: 'differs' }, `file states ${num(stated)}`)]));
    const pct = f.parts ? ` (${((f.passed * 100) / f.parts).toFixed(1)}%)` : '';
    s.append(el('div', { class: 'summary' }, stat('parts', num(f.parts), f.parts_differ ? f.stated_parts : null),
      stat('good', num(f.passed) + pct, f.good_differs ? f.stated_good : null), stat('failed', num(f.failed)),
      stat('wafers', num(f.wafers.length)), stat('tests', num(f.tests)), stat('records', num(f.records))));
    const kv = (pairs) => el('dl', { class: 'kv two' }, ...pairs.filter(([, v]) => v).flatMap(([k2, v]) => [el('dt', {}, k2), el('dd', {}, v)]));
    s.append(el('h3', {}, 'Lot'), kv([['Lot', f.lot], ['Sublot', f.sublot], ['Part type', f.part_type], ['Job', f.job], ['Tester', f.tester], ['Node', f.node],
      ['Started', f.start ? when(f.start) : ''], ['Finished', f.finish ? when(f.finish) : ''],
      ['Heads and sites', f.heads ? `${plural(f.heads, 'head')}, ${plural(f.sites, 'site')}` : ''], ['Tests', f.tests ? `${num(f.tests)}, ${num(f.tests_with_limits)} with limits, ${num(f.tests_with_units)} with units` : ''],
      ['Ended abnormally', f.abnormal ? plural(f.abnormal, 'part') : ''], ['No pass/fail result', f.no_pass_fail ? plural(f.no_pass_fail, 'part') : '']]));
    if (f.start) s.append(el('p', { class: 'hint' }, 'Times are the tester’s local time.'));
    if (f.wafers.length) {
      s.append(el('h3', {}, `Wafers (${num(f.wafers.length)})`), table('Wafers', ['Wafer', 'Head', 'Parts', 'Good', 'Stated parts', 'Started', 'Notes'],
        f.wafers.map((x) => [x.wafer || '–', x.head, num(x.parts), num(x.passed), x.stated_parts == null ? '–' : num(x.stated_parts), when(x.start),
          [x.unclosed ? 'No WRR' : '', x.parts_differ ? 'Part count differs' : '', x.good_differs ? 'Good count differs' : ''].filter(Boolean).join(', ')]), [1, 2, 3, 4]));
      if (f.parts_outside_wafers) s.append(el('p', { class: 'hint' }, `${num(f.parts_outside_wafers)} parts are outside any wafer.`));
    }
    for (const [name, rows] of [['Hard bins', f.hard_bins], ['Soft bins', f.soft_bins]]) {
      if (rows.length) s.append(el('h3', {}, `${name} (${num(rows.length)})`), table(name, ['Bin', 'Parts', 'Pass or fail', 'Name'], rows.map((b) => [b.number, num(b.parts), b.pass_fail || '–', b.name || '–']), [0, 1]));
    }
    w.append(s);
  });
  // Records most files hold that this one lacks, and which of them the repair can add from the file's own records.
  const usual = info.files.flatMap((f) => f.usual_missing || []);
  if (usual.length) {
    const addable = [...new Set(usual.filter((u) => u.can_add).map((u) => u.record))];
    w.append(el('h3', {}, 'Not in this file (optional)'),
      el('ul', { class: 'usual' }, ...[...new Set(usual.map((u) => u.note.split(/(?<=\.)\s/)[0] + (u.can_add ? '\n+' : '')))].map((t) => el('li', {}, t.replace('\n+', ''), t.endsWith('\n+') ? el('span', { class: 'can' }, ' Can be added.') : ''))));
    if (addable.length && !entry.res?.edited && !entry.opts.addSummaries) {
      w.append(el('div', { class: 'actions' }, el('button', { type: 'button', onclick: async () => {
        entry.opts.addSummaries = true;
        await runRepair(entry);
        select(entry.id, 'Problems');
      } }, `Add ${listing(addable)} records`)));
    }
  }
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

function exportView(entry, panel) {
  const w = el('div');
  w.append(el('h3', {}, 'File'), fileExport(entry), el('h3', {}, 'CSV tables'), tableExport(entry));
  // Joined files are already separated; splitting by wafer as well would only confuse the two.
  if (joinedCount(entry.info) < 2) w.append(el('h3', {}, 'Split'), splitView(entry));
  panel.append(w);
}

// The repaired file, in the format chosen.
function fileExport(entry) {
  const to = el('select', { 'aria-label': 'Output format' }, el('option', { value: 'keep' }, 'Same as the input'), el('option', { value: 'stdf' }, 'STDF'), el('option', { value: 'atdf' }, 'ATDF'));
  to.value = entry.opts.to;
  to.addEventListener('change', () => { entry.opts.to = to.value; });
  const row = el('div', { class: 'actions' }, el('span', {}, 'Format'), picker(to));
  for (let p = 0; p < entry.res.pieces; p++) {
    row.append(el('button', { type: 'button', onclick: async () => {
      if (entry.repairedWith !== JSON.stringify(entry.opts)) {
        if (entry.res.edited && !(await confirm('This file has edits. Writing it with other options repairs it again, which removes them. Continue?'))) return;
        await runRepair(entry);
      }
      if (entry.res.fatal) alert(entry.res.fatal); else await downloadPiece(entry, p);
    } }, entry.res.pieces > 1 ? `Download file ${p + 1}` : 'Download file'));
  }
  return row;
}

function tableExport(entry) {
  const { id } = entry;
  const prev = el('div');
  const errs = el('div', { class: 'notice', role: 'alert', hidden: '' });
  // Tables are made when they are asked for.
  const make = async (names) => {
    errs.hidden = true;
    try {
      await ask({ type: 'export', id, tables: names, maxBytes: EXPORT_LIMIT });
      return true;
    } catch (err) {
      errs.hidden = false;
      errs.textContent = String(err.message);
      return false;
    }
  };
  const preview = (key) => working('Preparing the table…', async () => {
    if (!(await make([key]))) return;
    const { text } = await ask({ type: 'export-preview', id, table: key, lines: 20 });
    const rows = parseCsv(text).filter((r) => r.length > 1 || r[0] !== '');
    const head = rows[0] || [];
    const mark = head.indexOf('written_by_tool');
    prev.textContent = '';
    prev.append(el('h4', { tabindex: '-1' }, `First rows of ${key}`), table(`First rows of ${key}`, head, rows.slice(1).map((r) => r.map((c, i) => (i === mark && c === 'true' ? el('span', { class: 'mk' }, c) : c)))));
    prev.querySelector('h4').focus();
  });
  const rows = TABLES.map(([key, label, what]) => [label, what, num(roughRows(entry.info, key)),
    el('span', { class: 'row-actions' },
      el('button', { type: 'button', class: 'small', 'aria-label': `Preview ${key}`, onclick: () => preview(key) }, 'Preview'),
      el('button', { type: 'button', class: 'small', 'aria-label': `Download ${key} as CSV`, onclick: async () => { if (await make([key])) await downloadCsv(entry, key); } }, 'Download'))]);
  return el('div', {}, table('CSV tables', ['Table', 'What it holds', 'About rows', ''], rows, [2]),
    el('div', { class: 'actions' }, el('button', { type: 'button', onclick: async () => {
      const names = TABLES.map(([k]) => k);
      if (await make(names)) await downloadZip(entry, names);
    } }, 'Download all (zip)')),
    el('p', { class: 'hint' }, 'A row that holds a value the repair wrote has written_by_tool set to true. Times are the tester’s local time.'),
    errs, prev);
}

async function downloadCsv(entry, tableName) {
  await download({ type: 'export-bytes', id: entry.id, table: tableName }, `${stem(entry.file.name)}.${tableName}.csv`, 'text/csv');
}

function downloadZip(entry, names) {
  return working('Building the zip file…', async () => {
    const out = [];
    for (const n of names) out.push({ name: `${stem(entry.file.name)}.${n}.csv`, bytes: (await ask({ type: 'export-bytes', id: entry.id, table: n })).bytes });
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

// Splitting is offered only where it would make more than one file.
function splitView(entry) {
  const { id, file, info } = entry;
  const wafers = new Set(info.files.flatMap((f) => f.wafers.map((x) => x.wafer))).size;
  const heads = Math.max(0, ...info.files.map((f) => f.heads));
  const choices = [...(wafers > 1 ? [['wafer', 'By wafer']] : []), ...(heads > 1 ? [['head', 'By head']] : [])];
  if (!choices.length) return el('p', { class: 'hint' }, 'This file has one wafer and one test head at most, so there is nothing to split.');
  if (!choices.some(([k]) => k === entry.splitBy)) entry.splitBy = choices[0][0];
  const out = el('div');
  const show = () => {
    out.textContent = '';
    const m = entry.split;
    if (!m) return;
    out.append(el('h4', { tabindex: '-1' }, plural(m.files.length, 'file')), madeTable(`split:${id}`, m, 'Files made by the split'));
    if (m.files.length > 1) out.append(el('div', { class: 'actions' }, el('button', { type: 'button', onclick: () => downloadMade(`split:${id}`, m, `${stem(file.name)}.split.zip`) }, 'Download all files (zip)')));
    out.append(notesList(m.notes));
  };
  const go = el('button', { type: 'button', onclick: async () => {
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
    out.querySelector('h4')?.focus();
  } }, choices.length > 1 ? 'Split' : `Split ${choices[0][1].toLowerCase()}`);
  const wrap = el('div', {}, el('div', { class: 'actions' }, ...(choices.length > 1 ? [segmented('Split by', choices, entry.splitBy, (k) => { entry.splitBy = k; entry.split = null; out.textContent = ''; })] : []), go),
    el('p', { class: 'hint' }, entry.res?.edited ? 'Split does not use your edits yet: it starts from the original file.' : 'Split starts from the original file, repaired with the default options.'), out);
  show();
  return wrap;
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
  d.append(el('div', { class: 'actions' }, back), title,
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
    const up = el('button', { type: 'button', class: 'small', 'aria-label': `Move ${e.file.name} up`, onclick: () => move(i - 1) }, '↑');
    const dn = el('button', { type: 'button', class: 'small', 'aria-label': `Move ${e.file.name} down`, onclick: () => move(i + 1) }, '↓');
    up.disabled = i === 0;
    dn.disabled = i === merge.order.length - 1;
    list.append(el('li', { class: 'optrow' }, c, ` ${e.file.name} `, el('span', { class: 'dim' }, size(e.file.size)), ' ', up, ' ', dn));
  });
  const stops = el('div');
  d.append(stops, el('fieldset', {}, el('legend', {}, 'Files, in the order of the wafers in the result'), list));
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
  const differing = check.rows.filter((r) => r.differs);
  rest.append(el('h3', {}, 'Check'), differing.length
    ? table('Fields that differ between the files', ['Field', ...check.names], differing.map((r) => [r.label, ...r.values.map((v) => mark(true, v))]))
    : el('p', {}, 'Lot, part type, job and tester match in every file.'));
  if (check.blockers.length) stops.append(el('div', { class: 'notice', role: 'alert' }, el('b', {}, 'The files cannot be merged'), el('ul', {}, ...check.blockers.map((b) => el('li', {}, b))),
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
    el('label', { class: 'optrow' }, 'Name ', nm), el('label', { class: 'optrow' }, 'Format ', picker(fmt)),
    el('p', { class: 'hint' }, `${num(check.parts)} parts on ${num(check.wafers)} ${check.wafers === 1 ? 'wafer' : 'wafers'} expected.`)),
    el('div', { class: 'actions' }, go), el('p', { class: 'hint' }, check.blockers.length ? 'Merge is not available because of the reasons above.' : 'The first file’s header is used, with the earliest start time. Counts and bin totals are rebuilt from the parts.'), resultBox);
  showResult();
}


// ---- Problems ----------------------------------------------------------------------------------------------------
function repairView(entry) {
  const w = el('div');
  const o = entry.opts;
  const { info } = entry;
  const check = (key, label) => {
    const c = el('input', { type: 'checkbox' });
    c.checked = o[key];
    c.addEventListener('change', () => { o[key] = c.checked; stale(); });
    return el('label', { class: 'optrow' }, c, ' ' + label);
  };
  const note = el('div', { class: 'notice stale', hidden: '' }, 'The options changed after the last repair. Repair again to use them.');
  // A button is offered only when repairing would change something: a clean file with other options, or changed options.
  const go = el('button', { type: 'button', class: 'primary', onclick: async () => {
    if (entry.res?.edited && !(await confirm('This file has edits. Repairing again removes them. Continue?'))) return;
    await runRepair(entry);
    draw();
    result.querySelector('h3')?.focus();
  } });
  const goRow = el('div', { class: 'actions' }, go);
  const stale = () => {
    const other = JSON.stringify(o) !== (entry.res ? entry.repairedWith : JSON.stringify(defaultOpts()));
    note.hidden = !(entry.res && other);
    go.hidden = !other;
    go.textContent = entry.res ? 'Repair again' : 'Repair';
  };
  const result = el('div');
  // What this file holds decides which options are offered.
  const found = [...info.top_defects.map((x) => x.problem), ...(entry.res?.report.issues || []).map((x) => x.problem)];
  const unclosed = found.some((t) => t.includes('never closed by a PRR'));
  const unknown = (info.files || []).some((f) => Object.keys(f.record_counts).some((k) => /^\d+\.\d+$/.test(k) && k.split('.')[0] < 200));
  const missing = [...new Set((info.files || []).flatMap((f) => f.usual_missing || []).filter((u) => u.can_add).map((u) => u.record))];
  const options = el('details', { class: 'options-box' }, el('summary', {}, 'Repair options'),
    check('synthesise', 'Add records the file is missing (MIR, PIR, PRR, WIR, WRR, PCR, MRR). A missing FAR is always added.'),
    ...(o.dropUnclosed || unclosed ? [check('dropUnclosed', 'Remove parts that never finished, instead of closing them')] : []),
    ...(o.dropUnknown || unknown ? [check('dropUnknown', 'Remove records with unknown types')] : []),
    ...(o.addSummaries || missing.length ? [check('addSummaries', `Add ${listing(missing.length ? missing : ['HBR', 'SBR', 'TSR'])} records, counted from the parts and results`)] : []),
    check('addAtr', 'Add an audit record (ATR) when the file changes'));
  const draw = () => {
    result.textContent = '';
    if (entry.res) result.append(repairResult(entry));
    else if (info.top_defects.length) {
      result.append(el('ul', {}, ...info.top_defects.map((x) => el('li', {}, `${num(x.count)} × ${x.record}: ${x.problem} `, el('span', { class: 'dim' }, x.spec)))));
    } else result.append(el('p', {}, 'No problems were found.'));
    stale();
  };
  w.append(result, note, goRow, options);
  draw();
  return w;
}

function repairResult(entry) {
  const { res, id } = entry;
  const s = res.report.summary || {};
  const w = el('div');
  if (res.fatal) return (w.append(el('h3', { tabindex: '-1' }, 'Cannot be repaired'), el('div', { class: 'notice' }, res.fatal)), w);
  // Summary records added because they were asked for are named.
  const added = res.report.issues.filter((i) => i.severity === 'info' && i.action === 'synthesised' && ['HBR', 'SBR', 'TSR'].includes(i.record) && !i.edit);
  // One sentence: how many problems were put right, and how many were not.
  const fixed = res.report.issues.filter((i) => i.severity !== 'info' && i.action !== 'left as it is' && i.action !== 'noted').length;
  const left = stillWrong(res).length;
  const done = [fixed ? `${plural(fixed, 'problem')} repaired.` : '', left ? `${plural(left, 'problem')} could not be repaired.` : ''].filter(Boolean).join(' ');
  w.append(el('h3', { tabindex: '-1', class: 'result' }, done || (added.length ? 'Records added.' : 'Nothing needed to change.')));
  if (left) w.append(el('p', { class: 'hint' }, 'The specification does not say what the right value is. If you know it, type it on the Records tab with Edit ticked.'));
  if (added.length) {
    const what = listing(added.map((i) => i.problem.match(/(\d+ [A-Z]{3})/)?.[1] || i.record));
    w.append(el('div', { class: 'notice added' }, el('b', {}, `Added: ${what} records. `), 'They are counted from the parts and results in this file.'));
  }
  if (res.edited) {
    w.append(el('div', { class: 'notice edited' }, 'This file has edits. The list shows the original findings, then every edit. ',
      el('button', { type: 'button', class: 'small', onclick: async () => {
        if (!(await confirm('Undo every edit and go back to the repaired file?'))) return;
        entry.bad = null;
        entry.exp = null;
        await working('Reverting the edits…', async () => Object.assign(res, await ask({ type: 'revert', id })));
        select(id, 'Records', false);
      } }, 'Revert all edits')));
  }
  w.append(issuesView(res, (p, i, field) => { entry.q = { kind: '', text: '' }; entry.pos = { piece: p, from: Math.floor(i / 50) * 50 }; entry.focus = { piece: p, index: i, field }; entry.original = false; entry.show('Records'); }));
  return w;
}

// The report's words for what was done, as words for a person.
const DONE = { synthesised: 'added', defaulted: 'set to a default', dropped: 'removed', truncated: 'shortened', placeholder: 'placeholder written',
  derived: 'worked out', 'left as it is': 'not repaired', 'edited by you': 'edited', 'deleted by you': 'deleted' };

// Rows of one problem type drawn when its group is opened, and in the list as a whole.
const GROUP_ROWS = 200, ALL_ROWS = 1000;

function issuesView(res, goto) {
  const issues = res.report.issues;
  const anyEdit = issues.some((i) => i.edit);
  if (!issues.length) return el('p', {}, 'No problems were found.');
  const wrap = el('div');
  const sev = el('select', { 'aria-label': 'Severity' }, ...[['all', 'All severities'], ['error', 'Errors'], ['warning', 'Warnings'], ['info', 'Information']].map(([v, t]) => el('option', { value: v }, t)));
  const q = el('input', { type: 'search', class: 'find', placeholder: 'Search issues', 'aria-label': 'Search issues' });
  const count = el('span', { class: 'dim' });
  const tb = el('tbody');
  const open = new Set();
  const name = (i) => i.record + (i.field ? ' · ' + i.field : '');
  const text = (i) => i.problem + (i.detail ? ` (${i.detail})` : '');
  const row = (i, attrs = {}) => {
    const where = [i.spec, i.at == null ? '' : `position ${i.at}${anyEdit && !i.edit ? ' (original)' : ''}`].filter(Boolean).join(' · ');
    return el('tr', attrs, el('td', { class: `sev-${i.severity}` }, i.severity),
      el('td', {}, i.piece == null ? name(i) : el('button', { type: 'button', class: 'link', title: 'Show this record', onclick: () => goto(i.piece, i.index, i.field) }, `${name(i)} #${i.index + 1}`)),
      el('td', {}, text(i), el('small', { class: 'dim where' }, where)), el('td', {}, DONE[i.action] || i.action));
  };
  const note = (words) => el('tr', {}, el('td', { colspan: '4', class: 'dim' }, words));
  // Problems of one type are one row that opens to list them.
  const group = (type, list) => {
    const i = list[0];
    const shown = open.has(type);
    const same = list.every((x) => text(x) === text(i));
    const toggle = () => {
      if (!open.delete(type)) open.add(type);
      draw();
      tb.querySelector(`button[data-type="${type}"]`)?.focus();
    };
    return el('tr', { class: 'group' }, el('td', { class: `sev-${i.severity}` }, i.severity),
      el('td', {}, el('button', { type: 'button', class: 'link', 'data-type': String(type), 'aria-expanded': String(shown), onclick: toggle }, `${shown ? '▾' : '▸'} ${name(i)} × ${num(list.length)}`)),
      el('td', {}, same ? text(i) : `${i.problem} (and similar)`, el('small', { class: 'dim where' }, i.spec)), el('td', {}, DONE[i.action] || i.action));
  };
  const draw = () => {
    tb.textContent = '';
    const t = q.value.toLowerCase();
    const rows = issues.filter((i) => (sev.value === 'all' || i.severity === sev.value) && (!t || JSON.stringify(i).toLowerCase().includes(t)));
    const types = new Map();
    for (const i of rows) {
      if (!types.has(i.type)) types.set(i.type, []);
      types.get(i.type).push(i);
    }
    count.textContent = `${rows.length} of ${issues.length}` + (types.size < rows.length ? ` · ${plural(types.size, 'type')}` : '');
    let drawn = 0;
    for (const [type, list] of types) {
      if (drawn++ >= ALL_ROWS) {
        tb.append(note(`Showing the first ${num(ALL_ROWS)} types. Narrow the search to see the rest.`));
        break;
      }
      if (list.length === 1) {
        tb.append(row(list[0]));
        continue;
      }
      tb.append(group(type, list));
      if (!open.has(type)) continue;
      for (const i of list.slice(0, GROUP_ROWS)) tb.append(row(i, { class: 'member' }));
      if (list.length > GROUP_ROWS) tb.append(note(`Showing the first ${GROUP_ROWS} of ${num(list.length)}. Search, or save the JSON report for all of them.`));
    }
  };
  sev.addEventListener('change', draw);
  q.addEventListener('input', draw);
  wrap.append(el('div', { class: 'filters' }, picker(sev), q, count),
    el('div', { class: 'scroll tall', role: 'region', 'aria-label': 'Issues', tabindex: '0' },
      el('table', { class: 'issues' }, el('thead', {}, el('tr', {}, ...['Severity', 'Record', 'Problem', 'What was done'].map((h) => el('th', { scope: 'col' }, h)))), tb)));
  draw();
  return wrap;
}

// The summary of the file and the report of the repair, on the page, as text or JSON, to copy or save.
function reportTab(entry, panel, live) {
  const { id, file, info } = entry;
  const readable = info.exit_code !== 2;
  entry.report ??= { which: 'summary', as: 'text' };
  const pick = entry.report;
  if (!readable) pick.which = 'summary';
  const pre = el('pre');
  pre.tabIndex = 0;
  const said = el('span', { class: 'dim', role: 'status' });
  const get = async () => {
    if (pick.which === 'summary') return pick.as === 'json' ? JSON.stringify(info, null, 2) : entry.text;
    if (!entry.res) await runRepair(entry);
    if (pick.as === 'json') return JSON.stringify(entry.res.report, null, 2);
    return entry.res.fatal || (await ask({ type: 'text', id })).text;
  };
  let seq = 0;
  const show = async () => {
    const mine = ++seq;
    said.textContent = '';
    const text = await get();
    if (mine === seq && live()) pre.textContent = text;
  };
  const copy = el('button', { type: 'button', onclick: async () => {
    try {
      await navigator.clipboard.writeText(pre.textContent);
      said.textContent = 'Copied.';
    } catch {
      const r = document.createRange();
      r.selectNodeContents(pre);
      getSelection().removeAllRanges();
      getSelection().addRange(r);
      said.textContent = 'Selected. Press Ctrl+C (or Cmd+C) to copy.';
    }
  } }, 'Copy');
  const keep = el('button', { type: 'button', onclick: () => {
    const json = pick.as === 'json';
    save(new Blob([pre.textContent], { type: json ? 'application/json' : 'text/plain' }), `${stem(file.name)}.${pick.which}.${json ? 'json' : 'txt'}`);
  } }, 'Save file');
  panel.append(el('div', { class: 'pager' },
    ...(readable ? [segmented('Which report', [['summary', 'Summary'], ['report', 'Repair report']], pick.which, (k) => { pick.which = k; show(); })] : []),
    segmented('Format', [['text', 'Text'], ['json', 'JSON']], pick.as, (k) => { pick.as = k; show(); }),
    el('span', { class: 'grow' }), said, copy, keep), pre);
  show();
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
  const goTo = el('label', {}, 'Go to ', jump);
  // The key is shown only where something on the page is marked.
  const legend = el('span', { class: 'hint legend', hidden: '' }, 'Key: ', el('span', { class: 'mk' }, 'repaired'),
    ' (a placeholder is not a measurement) ', el('span', { class: 'mk me' }, 'edited'));
  // Records are shown as the file is written, until the switch says otherwise.
  const atdf = () => (entry.view ?? (res.ext === 'atdf' ? 'atdf' : 'stdf')) === 'atdf';
  const views = segmented('Show fields as', [['atdf', 'ATDF'], ['stdf', 'STDF']], atdf() ? 'atdf' : 'stdf', (k) => { entry.view = k; keepPlace(); load(); });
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
    const view = atdf() ? 'atdf' : 'stdf';
    info.textContent = on ? 'Searching…' : 'Loading…';
    prev.disabled = next.disabled = true;
    const res = on ? await ask({ type: 'found', id, piece, kind: q.kind, text: q.text, from, count: PAGE, edit: ctx.editing, view })
      : await ask({ type: 'records', id, piece, from, count: PAGE, edit: ctx.editing, view });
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
    legend.hidden = !list.querySelector('.mk');
    prev.hidden = next.hidden = goTo.hidden = data.total <= PAGE;
    if (on && q.text.trim()) highlight(list, q.text, view === 'atdf');
    // The field an issue is about stays outlined while the view is drawn again, for instance when Edit is switched.
    if (entry.bad && entry.bad.piece === piece && !entry.focus) {
      const c = list.querySelector(`[data-i="${entry.bad.index}"]`);
      const s = c && fieldIn(c, entry.bad.field);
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
        const cell = f.field ? fieldIn(card, f.field) : null;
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
  wrap.append(el('div', { class: 'bar' },
    el('div', { class: 'pager' }, ...(sel ? [picker(sel)] : []), picker(kindSel), finder, clear, el('span', { class: 'grow' }), el('span', { class: 'views' }, el('span', { 'aria-hidden': 'true' }, 'Show as'), views), editLabel, el('label', {}, hide, ' Hide missing fields')),
    el('div', { class: 'pager' }, info, prev, next, goTo, legend)),
    errs, list);
  loadTypes();
  load();
  return wrap;
}

// Wrap each match of the search text in <mark>, in the field names and values of the records shown.
// The cell of a card that holds a field, by its name in either format.
function fieldIn(card, name) {
  const cells = [...card.querySelectorAll('.fields > span')];
  return cells.find((s) => s.dataset.f === name) || cells.find((s) => JSON.parse(s.dataset.alias || '[]').includes(name)) || null;
}

function highlight(root, text, atdf) {
  const t = text.includes('=') && (atdf || !/\s/.test(text.split('=')[0])) ? text.split('=').slice(1).join('=').trim() : text.trim();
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
    r.synth ? el('span', { class: 'mk' }, 'added') : '', r.mark ? el('span', { class: 'mk' }, r.mark) : '');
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
  if (r.noatdf) card.append(el('div', { class: 'hint' }, 'ATDF has no form for this record.'));
  const fields = el('div', { class: 'fields' });
  for (const f of r.fields || []) {
    // A blank ATDF field that carries a mark is what the mark is about, so it stays.
    if (hideMissing && (f.omitted || f.missing) && !(r.atdf && f.mark)) continue;
    fields.append(fieldCell(r, f, ctx, card));
  }
  card.append(fields);
  return card;
}

function fieldCell(r, f, ctx, card) {
  const plain = f.omitted ? el('span', { class: 'dim' }, 'not present') : f.missing ? el('span', { class: 'dim' }, r.atdf ? 'blank' : 'missing') : f.t ? el('span', { class: 'mono', title: `${f.v} seconds since 1 January 1970, in the tester's local time` }, f.t, el('span', { class: 'dim' }, ` (${f.v})`)) : el('span', { class: 'mono' }, f.v, ...(f.d ? [el('span', { class: 'dim' }, ` (${f.d})`)] : []));
  const cell = el('span', { title: `${f.n}${f.mark ? ' – ' + f.mark : ''}`, 'data-f': f.n }, el('i', {}, f.n + ' '));
  if (f.alias) cell.dataset.alias = JSON.stringify(f.alias);
  if (f.mark) cell.append(el('span', { class: 'mk' + (f.mark.startsWith('edited') ? ' me' : '') }, plain, ` (${f.mark})`));
  else cell.append(plain);
  if (!ctx.editing) return cell;
  if (f.ro) {
    cell.title = `${f.n}: ${f.ro}`;
    cell.classList.add('ro');
    return cell;
  }
  // In edit mode the value itself is the button.
  const value = cell.lastChild;
  const edit = el('button', { type: 'button', class: 'val', 'aria-label': `Edit ${f.n}`, title: 'Click to change' });
  value.replaceWith(edit);
  edit.append(value);
  edit.onclick = () => openEditor(cell, r, f, ctx);
  return cell;
}

function openEditor(cell, r, f, ctx) {
  // An ATDF field takes the text an ATDF file would hold; blank is how it says nothing is there.
  const save = r.atdf ? 'atdf' : 'set';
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
    el('button', { type: 'button', class: 'primary small', onclick: () => send(save) }, 'Save'),
    ...(f.opt ? [el('button', { type: 'button', class: 'small', onclick: () => send('missing') }, 'Set to missing')] : []),
    el('button', { type: 'button', class: 'small', onclick: cancel }, 'Cancel'));
  input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); send(save); } else if (e.key === 'Escape') cancel(); });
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
