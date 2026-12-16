// The Help menu and what it opens: the user guide, the diagnostic information and About.

import { report } from './log.js';

const GUIDE = './help.html';
const SOURCE = 'https://github.com/wafertools/stdf-tools';
const SUPPORT = 'https://wafertools.github.io/support/';

const el = (tag, attrs = {}, ...kids) => {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k.startsWith('on')) n.addEventListener(k.slice(2), v);
    else n.setAttribute(k, v);
  }
  n.append(...kids);
  return n;
};
const link = (href, text) => el('a', { href, target: '_blank', rel: 'noopener' }, text);

let app = { desktop: null, about: async () => ({}) };
let button = null;
let menu = null;

// Set the menu up. `about` asks the engine for its version; `desktop` is the Tauri API in the desktop app.
export function initHelp(options) {
  app = options;
  button = options.button;
  button.setAttribute('aria-haspopup', 'menu');
  button.setAttribute('aria-expanded', 'false');
  button.addEventListener('click', () => (menu ? closeMenu() : openMenu()));
  button.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    if (!menu) openMenu(e.key === 'ArrowUp');
  });
  // The desktop app's window is the app: a link opens in the person's browser instead of replacing it.
  if (app.desktop) {
    document.addEventListener('click', (e) => {
      const a = e.target.closest?.('a[href^="http"]');
      if (!a) return;
      e.preventDefault();
      app.desktop.core.invoke('plugin:opener|open_url', { url: a.href }).catch((err) => alert(`The link could not be opened: ${err}\n\n${a.href}`));
    });
  }
}

function openMenu(last) {
  const item = (label, go) => el('button', { type: 'button', role: 'menuitem', tabindex: '-1', onclick: () => { closeMenu(); go(); } }, label);
  menu = el('div', { role: 'menu', 'aria-label': 'Help', class: 'menu' },
    item('User guide', () => openGuide()),
    item('Copy diagnostic information…', openDiagnostics),
    item('Support wafertools…', () => openLink(SUPPORT)),
    item('About stdf-tools', openAbout));
  const items = [...menu.children];
  menu.addEventListener('keydown', (e) => {
    const i = items.indexOf(document.activeElement);
    const to = { ArrowDown: (i + 1) % items.length, ArrowUp: (i + items.length - 1) % items.length, Home: 0, End: items.length - 1 }[e.key];
    if (to != null) { e.preventDefault(); items[to].focus(); }
    else if (e.key === 'Escape') { e.preventDefault(); closeMenu(); }
    else if (e.key === 'Tab') closeMenu();
  });
  button.after(menu);
  button.setAttribute('aria-expanded', 'true');
  items[last ? items.length - 1 : 0].focus();
  document.addEventListener('pointerdown', outside);
}

const outside = (e) => { if (!menu.contains(e.target) && e.target !== button) closeMenu(false); };

function closeMenu(refocus = true) {
  if (!menu) return;
  document.removeEventListener('pointerdown', outside);
  menu.remove();
  menu = null;
  button.setAttribute('aria-expanded', 'false');
  if (refocus) button.focus();
}

function openLink(url) {
  const a = link(url, '');
  document.body.append(a);
  a.click();
  a.remove();
}

// A dialog over the page, so that the loaded files stay as they are. Escape and the Close button shut it.
function dialog(title, wide, ...kids) {
  const back = document.activeElement;
  const head = el('h2', { id: 'dlg-title', tabindex: '-1' }, title);
  const d = el('dialog', { 'aria-labelledby': 'dlg-title', class: wide ? 'wide' : '' },
    el('div', { class: 'dlg-head' }, head, el('button', { type: 'button', onclick: () => d.close() }, 'Close')),
    el('div', { class: 'dlg-body' }, ...kids));
  d.addEventListener('close', () => {
    d.remove();
    (back && back.isConnected && back !== document.body ? back : button).focus();
  });
  document.body.append(d);
  d.showModal();
  head.focus();
  return d;
}

// The guide is one page, `help.html`, read here without leaving the app. `section` is the id to open at.
export async function openGuide(section) {
  let main;
  try {
    const res = await fetch(GUIDE);
    if (!res.ok) throw new Error(String(res.status));
    main = new DOMParser().parseFromString(await res.text(), 'text/html').querySelector('main');
  } catch (e) {
    alert(`The user guide could not be read (${e.message}).`);
    return;
  }
  const d = dialog('User guide', true, ...main.childNodes);
  const body = d.querySelector('.dlg-body');
  body.classList.add('guide');
  const show = (id) => {
    const at = body.querySelector(`#${CSS.escape(id)}`);
    if (!at) return;
    at.setAttribute('tabindex', '-1');
    at.focus({ preventScroll: true });
    at.scrollIntoView();
  };
  // The guide's own links move within the dialog, not the page behind it.
  body.addEventListener('click', (e) => {
    const a = e.target.closest('a[href^="#"]');
    if (!a) return;
    e.preventDefault();
    show(a.getAttribute('href').slice(1));
  });
  if (section) show(section);
}

const system = () => [`System: ${navigator.userAgent}`, `Engine: ${app.desktop ? 'native (desktop app)' : 'WebAssembly (browser)'}`];

async function engine() {
  try { return await app.about(); } catch { return {}; }
}

async function openDiagnostics() {
  const a = await engine();
  const text = report([`stdf-tools ${a.version || 'unknown version'}${a.built ? `, built ${a.built}` : ''}`, ...system()]);
  const box = el('textarea', { readonly: '', rows: '14', 'aria-label': 'Diagnostic information', spellcheck: 'false' });
  box.value = text;
  const said = el('span', { role: 'status' });
  const copy = el('button', { type: 'button', class: 'primary', onclick: async () => {
    try {
      await navigator.clipboard.writeText(text);
      said.textContent = 'Copied.';
    } catch {
      box.select();
      said.textContent = document.execCommand('copy') ? 'Copied.' : 'Select the text and copy it.';
    }
  } }, 'Copy');
  dialog('Diagnostic information', true,
    el('p', {}, 'This is what will be copied: your system and what stdf-tools has done since it opened. File names are left out. Add it to your ', link(`${SOURCE}/issues`, 'problem report'), '.'),
    box, el('div', { class: 'actions' }, copy, said));
}

async function openAbout() {
  const a = await engine();
  const row = (k, v) => [el('dt', {}, k), el('dd', {}, v)];
  dialog('About stdf-tools', false,
    el('p', {}, 'Inspect, repair, convert, export, split and merge STDF and ATDF test data files. Your files stay on this computer.'),
    el('dl', {},
      ...row('Version', a.version || 'unknown'),
      ...row('Built', a.built || 'unknown'),
      ...row('Engine', app.desktop ? 'Native (desktop app)' : 'WebAssembly (browser)'),
      ...row('Licence', 'MIT. Copyright © 2026 Paul Robins')),
    el('p', { class: 'links' },
      link(app.desktop ? 'https://wafertools.github.io/stdf-tools/help.html' : GUIDE, 'User guide'),
      link(SOURCE, 'Source code'),
      link('https://wafertools.github.io/', 'wafertools'),
      link(SUPPORT, 'Support')));
}
