// A themed dropdown in place of a <select>'s own list, which the desktop app's web view draws in the system's colours and
// font whatever the page's theme. The <select> stays, out of sight, as the holder of the choice: code reads and sets
// its `value` and listens for `change` as before.

let shut = null; // closes the one open list

const labelOf = (select) => select.getAttribute('aria-label')
  || [...(select.closest('label')?.childNodes || [])].filter((n) => n.nodeType === 3).map((n) => n.textContent).join('').trim();

export function picker(select) {
  const wrap = document.createElement('span');
  wrap.className = 'picker';
  const button = document.createElement('button');
  button.type = 'button';
  button.setAttribute('role', 'combobox');
  button.setAttribute('aria-haspopup', 'listbox');
  button.setAttribute('aria-expanded', 'false');
  const sync = () => {
    const name = labelOf(select);
    if (name) button.setAttribute('aria-label', name);
    button.textContent = select.selectedOptions[0]?.textContent ?? '';
  };
  const own = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value');
  sync();
  if (select.parentNode) select.before(wrap);
  wrap.append(select, button);
  select.classList.add('sr');
  select.tabIndex = -1;
  select.setAttribute('aria-hidden', 'true');
  Object.defineProperty(select, 'value', { get: () => own.get.call(select), set: (v) => { own.set.call(select, v); sync(); } });
  select.addEventListener('change', sync);
  new MutationObserver(sync).observe(select, { childList: true, subtree: true });
  // The label may be written after the wrapper is placed in it.
  queueMicrotask(sync);
  button.addEventListener('click', (e) => { e.preventDefault(); if (button.getAttribute('aria-expanded') === 'true') shut(); else open(select, button); });
  button.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    open(select, button);
  });
  return wrap;
}

function open(select, button) {
  shut?.();
  const list = document.createElement('div');
  list.className = 'options';
  list.setAttribute('role', 'listbox');
  list.setAttribute('aria-label', button.getAttribute('aria-label') || '');
  const rows = [];
  const row = (o) => {
    const r = document.createElement('div');
    r.setAttribute('role', 'option');
    r.setAttribute('aria-selected', String(o.selected));
    r.tabIndex = -1;
    r.textContent = o.textContent;
    r.addEventListener('click', (e) => { e.preventDefault(); choose(o.value); });
    rows.push({ r, o });
    list.append(r);
  };
  for (const child of select.children) {
    if (child.tagName !== 'OPTGROUP') { row(child); continue; }
    const head = document.createElement('div');
    head.className = 'group';
    head.setAttribute('role', 'presentation');
    head.textContent = child.label;
    list.append(head);
    for (const o of child.children) row(o);
  }
  // Inside a <label> a click would be passed on to the labelled control, so the list sits on the page itself.
  document.body.append(list);

  const at = button.getBoundingClientRect();
  const below = innerHeight - at.bottom - 12;
  const up = below < 200 && at.top > below;
  list.style.maxHeight = `${Math.max(120, up ? at.top - 12 : below)}px`;
  list.style.minWidth = `${at.width}px`;
  list.style.left = `${Math.max(8, Math.min(at.left, innerWidth - list.offsetWidth - 8))}px`;
  list.style.top = `${up ? Math.max(8, at.top - list.offsetHeight - 4) : at.bottom + 4}px`;

  const focus = (i) => {
    const x = rows[Math.max(0, Math.min(i, rows.length - 1))];
    x.r.focus({ preventScroll: true });
    x.r.scrollIntoView({ block: 'nearest' });
  };
  let typed = '';
  let timer = 0;
  const keys = (e) => {
    const i = rows.findIndex((x) => x.r === document.activeElement);
    const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: rows.length - 1 }[e.key];
    if (to != null) focus(to);
    else if (e.key === 'Enter' || e.key === ' ') { if (i >= 0) choose(rows[i].o.value); }
    else if (e.key === 'Escape' || e.key === 'Tab') close(true);
    else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      typed += e.key.toLowerCase();
      clearTimeout(timer);
      timer = setTimeout(() => { typed = ''; }, 600);
      const hit = rows.findIndex((x) => x.o.textContent.toLowerCase().startsWith(typed));
      if (hit >= 0) focus(hit);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const outside = (e) => { if (!list.contains(e.target) && !button.contains(e.target)) close(false); };
  const away = () => close(false);
  function close(refocus) {
    shut = null;
    document.removeEventListener('keydown', keys, true);
    document.removeEventListener('pointerdown', outside, true);
    removeEventListener('resize', away);
    removeEventListener('blur', away);
    list.remove();
    button.setAttribute('aria-expanded', 'false');
    if (refocus) button.focus();
  }
  function choose(value) {
    const changed = value !== select.value;
    close(true);
    if (!changed) return;
    select.value = value;
    select.dispatchEvent(new Event('change', { bubbles: true }));
  }
  shut = () => close(false);
  document.addEventListener('keydown', keys, true);
  document.addEventListener('pointerdown', outside, true);
  addEventListener('resize', away);
  addEventListener('blur', away);
  button.setAttribute('aria-expanded', 'true');
  focus(rows.findIndex((x) => x.o.selected));
}
