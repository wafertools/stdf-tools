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
      repaired.set(id, { file, res, editing: false, opts });
    } catch (err) {
      repaired.set(id, { file, res: { exit: 2, fatal: String(err.message), pieces: 0, sizes: [], ext: 'stdf', report: { summary: {}, issues: [] }, seconds: 0 }, editing: false, opts });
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
// Problems that are still in the file as it would be downloaded now: values the tool left as they are because the spec
// does not say what they should be. After edits only the check made after the edits counts.
function leftInFile(res, piece) {
  return res.report.issues.filter((i) => i.action === 'left as it is' && i.severity !== 'info' && (!res.edited || i.edit)
    && (i.piece == null || i.piece === piece));
}
function save(blob, name) {
  const a = el('a', { href: URL.createObjectURL(blob), download: name });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
}

function select(id, tab = 'Issues') {
  current = id;
  [...$('files').children].forEach((li, i) => li.firstChild.setAttribute('aria-current', String([...repaired.keys()][i] === id)));
  const entry = repaired.get(id);
  const { file, res } = entry;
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
      const left = leftInFile(res, p);
      if (left.length) {
        const list = left.slice(0, 5).map((i) => `  ${i.record}${i.field ? ' ' + i.field : ''}: ${i.problem}`).join('\n');
        const more = left.length > 5 ? `\n  and ${left.length - 5} more` : '';
        const what = left.length === 1 ? 'one value that breaks' : `${left.length} values that break`;
        if (!confirm(`This file still has ${what} the specification:\n\n${list}${more}\n\nThe tool could not repair these, because the specification does not say what the right value is. Download the file anyway?`)) return;
      }
      const { bytes } = await ask({ type: 'piece', id, piece: p });
      save(new Blob([bytes]), outName(file.name, res, p));
    } }, res.pieces > 1 ? `Download file ${p + 1}` : 'Download repaired file'));
  }
  actions.append(el('button', { type: 'button', onclick: async () => {
    const { text } = await ask({ type: 'text', id });
    save(new Blob([text], { type: 'text/plain' }), stem(file.name) + '.report.txt');
  } }, 'Report (text)'), el('button', { type: 'button', onclick: () => save(new Blob([JSON.stringify(res.report, null, 2)], { type: 'application/json' }), stem(file.name) + '.report.json') }, 'Report (JSON)'));
  if (res.edited) {
    actions.append(el('button', { type: 'button', onclick: async () => {
      if (!confirm('Undo every edit and go back to the repaired file?')) return;
      entry.bad = null;
      Object.assign(res, await ask({ type: 'revert', id }));
      select(id, 'Records');
    } }, 'Revert all edits'));
  }
  d.append(actions);
  if (res.edited) d.append(el('div', { class: 'notice edited' }, 'This file has edits. The counts above are for the edited file; the report lists the original findings, then every edit.'));

  const tabs = el('div', { role: 'tablist' });
  const body = el('div');
  const views = { Issues: () => issuesView(res, (p, i, field) => { entry.q = { kind: '', text: '' }; entry.pos = { piece: p, from: Math.floor(i / 50) * 50 }; entry.focus = { piece: p, index: i, field }; open('Records'); }), Records: () => recordsView(id, entry), Report: () => reportView(id, res), 'Original file': () => originalView(file) };
  const open = (name) => {
    [...tabs.children].forEach((t) => t.setAttribute('aria-selected', String(t.textContent === name)));
    body.textContent = '';
    body.append(views[name]());
  };
  for (const name of Object.keys(views)) tabs.append(el('button', { role: 'tab', type: 'button', onclick: () => open(name) }, name));
  d.append(tabs, body);
  open(tab);
}

function issuesView(res, goto) {
  const issues = res.report.issues;
  const anyEdit = issues.some((i) => i.edit);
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
      tb.append(el('tr', {}, el('td', { class: `sev-${i.severity}` }, i.severity), el('td', { class: 'mono' }, i.at == null ? '–' : String(i.at) + (anyEdit && !i.edit ? ' (original)' : '')),
        el('td', {}, i.piece == null ? i.record + (i.field ? ' · ' + i.field : '') : el('button', { type: 'button', class: 'link', title: 'Show this record', onclick: () => goto(i.piece, i.index, i.field) }, `${i.record}${i.field ? ' · ' + i.field : ''} #${i.index + 1}`)), el('td', {}, i.spec),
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

// ---- records and the editor -------------------------------------------------------------------------------------
const EDIT_LIMIT = 200 * 1024 * 1024;
const esc = (t) => t.replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replace(/\t/g, '\\t');

// Make one change at once: it is checked, applied and the file is checked again. Shows what was refused, if anything.
async function applyNow(entry, id, piece, line, onError) {
  $('busy').hidden = false;
  $('busy-text').textContent = 'Applying the edit…';
  try {
    Object.assign(entry.res, await ask({ type: 'apply', id, piece, edits: line, opts: entry.opts }));
    entry.scroll = window.scrollY;
    entry.bad = null; // positions may have moved
    select(id, 'Records');
  } catch (err) {
    onError(String(err.message).split('\n').map((l) => {
      const [i, f, m] = l.split('\t');
      return m === undefined ? l : `Record ${Number(i) + 1}${f ? ' · ' + f : ''}: ${m}`;
    }).join('\n'));
  } finally {
    $('busy').hidden = true;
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
  const jump = el('input', { type: 'number', min: '1', 'aria-label': 'Go to record number' });
  jump.style.cssText = 'width:90px;font:inherit;padding:5px;border-radius:6px;border:1px solid var(--line);background:var(--bg-in);color:var(--text)';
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
    if (on) { info.textContent = 'Searching…'; prev.disabled = next.disabled = true; }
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
  wrap.append(el('p', { class: 'hint' }, 'Values the tool wrote are highlighted orange and say what they are. A placeholder is not a measurement. Values you changed are highlighted blue.'),
    el('div', { class: 'bar' },
      el('div', { class: 'pager' }, ...(sel ? [sel] : []), prev, next, info, el('span', { class: 'grow' }), editLabel, el('label', {}, hide, ' Hide missing fields'), 'Go to', jump),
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

window.addEventListener('beforeunload', (e) => {
  if ([...repaired.values()].some((x) => x.res.edited)) { e.preventDefault(); e.returnValue = ''; }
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
