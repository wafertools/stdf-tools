import { zip } from './zip.js';

const $ = (id) => document.getElementById(id);
const GB = 1024 ** 3;
const worker = new Worker('./worker.js', { type: 'module' });
let nextReq = 1;
const waiting = new Map();
const repaired = new Map(); // id -> { file, res }
let current = null;
let hideMissing = false;

worker.onmessage = (e) => {
  const m = e.data;
  const w = waiting.get(m.req ?? `r${m.id}`);
  if (!w) return;
  waiting.delete(m.req ?? `r${m.id}`);
  m.type === 'error' ? w.reject(new Error(m.message)) : w.resolve(m);
};
worker.onerror = (e) => alert('The repair engine could not start: ' + (e.message || 'unknown error'));

function ask(msg, transfer, key) {
  const req = key ?? nextReq++;
  return new Promise((resolve, reject) => {
    waiting.set(req, { resolve, reject });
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

function options() {
  const to = $('o-to').value;
  return { format: 'auto', to: to === 'keep' ? 'keep' : to, synthesise: $('o-synth').checked, dropUnknown: $('o-unknown').checked, dropUnclosed: $('o-unclosed').checked, addAtr: $('o-atr').checked };
}

// ---- start screen ----------------------------------------------------------------------------------------------
const drop = $('drop');
drop.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); $('pick').click(); } });
drop.addEventListener('click', (e) => { if (e.target !== $('pick')) { e.preventDefault(); $('pick').click(); } });
for (const t of ['dragenter', 'dragover']) drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.add('over'); });
for (const t of ['dragleave', 'drop']) drop.addEventListener(t, (e) => { e.preventDefault(); drop.classList.remove('over'); });
drop.addEventListener('drop', (e) => run([...e.dataTransfer.files]));
$('pick').addEventListener('change', (e) => run([...e.target.files]));
$('again').addEventListener('click', () => {
  for (const id of repaired.keys()) worker.postMessage({ type: 'free', id });
  repaired.clear();
  $('results').hidden = true;
  $('start').hidden = false;
  $('pick').value = '';
});

async function run(files) {
  if (!files.length) return;
  const total = files.reduce((a, f) => a + f.size, 0);
  const warn = $('warn');
  warn.hidden = true;
  const tooBig = files.find((f) => f.size > 3 * GB);
  if (tooBig) {
    warn.textContent = `${tooBig.name} is ${size(tooBig.size)}. A browser tab can use at most 4 GB of memory, so files over 3 GB cannot be repaired here. Use the command-line tool for this file.`;
    warn.hidden = false;
    return;
  }
  if (total > GB && !confirm(`These files are ${size(total)} in total. The browser needs about the same amount of memory again to repair them, and may stop if the files are badly damaged. Continue?`)) return;

  $('busy').hidden = false;
  repaired.clear();
  const opts = options();
  let n = 0;
  for (const file of files) {
    $('busy-text').textContent = `Repairing ${file.name} (${++n} of ${files.length})…`;
    const id = n;
    try {
      const buf = await file.arrayBuffer();
      const res = await ask({ type: 'repair', id, name: file.name, buf, opts }, [buf], `r${id}`);
      repaired.set(id, { file, res });
    } catch (err) {
      repaired.set(id, { file, res: { exit: 2, fatal: String(err.message), pieces: 0, ext: 'stdf', report: { summary: {}, issues: [] }, seconds: 0 } });
    }
  }
  $('busy').hidden = true;
  showResults();
}

// ---- results ---------------------------------------------------------------------------------------------------
const EXIT = ['No problems found', 'Repaired', 'Cannot be repaired'];

function showResults() {
  $('start').hidden = true;
  $('results').hidden = false;
  const ul = $('files');
  ul.textContent = '';
  for (const [id, { file, res }] of repaired) {
    const b = el('button', { type: 'button', 'aria-current': 'false' },
      el('span', { class: `badge b${res.exit}` }, EXIT[res.exit]), file.name, el('small', {}, size(file.size)));
    b.addEventListener('click', () => select(id));
    ul.append(el('li', {}, b));
  }
  const pieces = [...repaired.values()].reduce((a, r) => a + r.res.pieces, 0);
  $('zip').hidden = pieces < 2;
  select(repaired.keys().next().value);
}

$('zip').addEventListener('click', async () => {
  $('busy').hidden = false;
  $('busy-text').textContent = 'Building the zip file…';
  const files = [];
  const used = new Set();
  for (const [id, { file, res }] of repaired) {
    for (let p = 0; p < res.pieces; p++) {
      const { bytes } = await ask({ type: 'piece', id, piece: p });
      files.push({ name: unique(used, outName(file.name, res, p)), bytes });
    }
    const { text } = await ask({ type: 'text', id });
    files.push({ name: unique(used, stem(file.name) + '.report.txt'), bytes: new TextEncoder().encode(text) });
  }
  $('busy').hidden = true;
  save(zip(files), 'stdf-repair-results.zip');
});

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
function save(blob, name) {
  const a = el('a', { href: URL.createObjectURL(blob), download: name });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
}

function select(id) {
  current = id;
  [...$('files').children].forEach((li, i) => li.firstChild.setAttribute('aria-current', String([...repaired.keys()][i] === id)));
  const { file, res } = repaired.get(id);
  const s = res.report.summary || {};
  const d = $('detail');
  d.textContent = '';
  d.append(el('h2', {}, file.name), el('div', {}, el('span', { class: `badge b${res.exit}` }, EXIT[res.exit]),
    `${res.report.format || ''} · ${size(file.size)} · ${res.seconds.toFixed(2)} s`));
  if (res.fatal) {
    d.append(el('div', { class: 'notice' }, res.fatal));
    return;
  }
  const stat = (label, v) => el('div', {}, el('b', {}, String(v ?? 0)), el('span', {}, label));
  d.append(el('div', { class: 'summary' }, stat('records read', s.records_read), stat('written', s.records_written),
    stat('repaired', s.records_repaired), stat('dropped', s.records_dropped), stat('added', s.records_synthesised),
    stat('errors', s.errors), stat('warnings', s.warnings)));
  if (res.pieces > 1) d.append(el('div', { class: 'notice' }, `This file held ${res.pieces} files joined end to end. They are split into ${res.pieces} separate files.`));

  const actions = el('div', { class: 'actions' });
  for (let p = 0; p < res.pieces; p++) {
    actions.append(el('button', { class: 'primary', type: 'button', onclick: async () => {
      const { bytes } = await ask({ type: 'piece', id, piece: p });
      save(new Blob([bytes]), outName(file.name, res, p));
    } }, res.pieces > 1 ? `Download file ${p + 1}` : 'Download repaired file'));
  }
  actions.append(el('button', { type: 'button', onclick: async () => {
    const { text } = await ask({ type: 'text', id });
    save(new Blob([text], { type: 'text/plain' }), stem(file.name) + '.report.txt');
  } }, 'Report (text)'), el('button', { type: 'button', onclick: () => save(new Blob([JSON.stringify(res.report, null, 2)], { type: 'application/json' }), stem(file.name) + '.report.json') }, 'Report (JSON)'));
  d.append(actions);

  const tabs = el('div', { role: 'tablist' });
  const body = el('div');
  const views = { Issues: () => issuesView(res), Records: () => recordsView(id, res), Report: () => reportView(id, res), 'Original file': () => originalView(file) };
  const open = (name) => {
    [...tabs.children].forEach((t) => t.setAttribute('aria-selected', String(t.textContent === name)));
    body.textContent = '';
    body.append(views[name]());
  };
  for (const name of Object.keys(views)) tabs.append(el('button', { role: 'tab', type: 'button', onclick: () => open(name) }, name));
  d.append(tabs, body);
  open('Issues');
}

function issuesView(res) {
  const issues = res.report.issues;
  if (!issues.length) return el('p', {}, 'No problems were found.');
  const wrap = el('div');
  const sev = el('select', {}, ...['all', 'error', 'warning', 'info'].map((v) => el('option', { value: v }, v === 'all' ? 'All severities' : v)));
  const q = el('input', { type: 'search', placeholder: 'Search issues', 'aria-label': 'Search issues' });
  q.style.cssText = 'font:inherit;padding:5px 10px;border-radius:6px;border:1px solid var(--line);background:var(--bg-in);color:var(--text)';
  const count = el('span', { class: 'dim' });
  const tb = el('tbody');
  const draw = () => {
    tb.textContent = '';
    const t = q.value.toLowerCase();
    const rows = issues.filter((i) => (sev.value === 'all' || i.severity === sev.value) && (!t || JSON.stringify(i).toLowerCase().includes(t)));
    count.textContent = `${rows.length} of ${issues.length}`;
    for (const i of rows.slice(0, 1000)) {
      tb.append(el('tr', {}, el('td', { class: `sev-${i.severity}` }, i.severity), el('td', { class: 'mono' }, i.at == null ? '–' : String(i.at)),
        el('td', {}, i.record + (i.field ? ' · ' + i.field : '')), el('td', {}, i.spec),
        el('td', {}, i.problem + (i.detail ? ` (${i.detail})` : '')), el('td', {}, i.action)));
    }
    if (rows.length > 1000) tb.append(el('tr', {}, el('td', { colspan: '6', class: 'dim' }, `Showing the first 1000. Narrow the search, or download the report for all ${rows.length}.`)));
  };
  sev.addEventListener('change', draw);
  q.addEventListener('input', draw);
  wrap.append(el('div', { class: 'filters' }, sev, q, count),
    el('table', {}, el('thead', {}, el('tr', {}, ...['Severity', 'At', 'Record · field', 'Spec', 'Problem', 'Action'].map((h) => el('th', {}, h)))), tb));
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

function recordsView(id, res) {
  const wrap = el('div');
  if (!res.pieces) return el('p', {}, 'There are no records to show.');
  let piece = 0, from = 0;
  const PAGE = 50;
  const list = el('div');
  const hide = el('input', { type: 'checkbox', id: 'hide-missing' });
  hide.checked = hideMissing;
  hide.onchange = () => { hideMissing = hide.checked; load(); };
  const info = el('span');
  const prev = el('button', { type: 'button' }, 'Previous');
  const next = el('button', { type: 'button' }, 'Next');
  const jump = el('input', { type: 'number', min: '1', 'aria-label': 'Go to record number' });
  jump.style.cssText = 'width:90px;font:inherit;padding:5px;border-radius:6px;border:1px solid var(--line);background:var(--bg-in);color:var(--text)';
  const sel = res.pieces > 1 ? el('select', { 'aria-label': 'File' }, ...Array.from({ length: res.pieces }, (_, i) => el('option', { value: i }, `File ${i + 1}`))) : null;
  const load = async () => {
    const { data } = await ask({ type: 'records', id, piece, from, count: PAGE });
    list.textContent = '';
    info.textContent = `Records ${data.total ? from + 1 : 0}–${Math.min(from + PAGE, data.total)} of ${data.total}`;
    prev.disabled = from <= 0;
    next.disabled = from + PAGE >= data.total;
    for (const r of data.records) list.append(recordView(r));
  };
  prev.onclick = () => { from = Math.max(0, from - PAGE); load(); };
  next.onclick = () => { from += PAGE; load(); };
  jump.onchange = () => { from = Math.max(0, (parseInt(jump.value, 10) || 1) - 1); load(); };
  if (sel) sel.onchange = () => { piece = +sel.value; from = 0; load(); };
  wrap.append(el('p', { class: 'hint' }, 'Values the tool wrote are highlighted and say what they are. A placeholder is not a measurement.'),
    el('div', { class: 'pager' }, ...(sel ? [sel] : []), prev, next, info, el('span', { class: 'grow' }), el('label', {}, hide, ' Hide missing fields'), 'Go to', jump), list);
  load();
  return wrap;
}

function recordView(r) {
  const head = el('div', { class: 'head' }, el('span', { class: 'name' }, r.name), el('span', { class: 'meta' }, `#${r.i + 1}`),
    r.synth ? el('span', { class: 'mk' }, 'added by the tool') : '', r.mark ? el('span', { class: 'mk' }, r.mark) : '');
  const card = el('div', { class: 'rec' }, head);
  if (r.raw) { card.append(el('div', { class: 'dim' }, r.raw)); return card; }
  const fields = el('div', { class: 'fields' });
  for (const f of r.fields || []) {
    if (hideMissing && (f.omitted || f.missing)) continue;
    const v = f.omitted ? el('span', { class: 'dim' }, 'not present') : f.missing ? el('span', { class: 'dim' }, 'missing') : el('span', { class: 'mono' }, f.v);
    const cell = el('span', { title: `${f.n}${f.mark ? ' – ' + f.mark : ''}` }, el('i', {}, f.n + ' '), f.mark ? el('span', { class: 'mk' }, v, ` (${f.mark})`) : v);
    fields.append(cell);
  }
  card.append(fields);
  return card;
}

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
