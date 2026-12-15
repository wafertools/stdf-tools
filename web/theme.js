// Colour theme: a data-theme attribute on <html> chooses the token set in themes.css. This module applies the choice, keeps
// it in localStorage and keeps the browser's window colour (<meta name="theme-color">) in step with it.
//
// 'auto' has no attribute: dark, or light when the system asks for light.

export const THEME_GROUPS = [
  { group: 'System', themes: [{ value: 'auto', label: 'Auto (system)' }] },
  { group: 'Light', themes: [
    { value: 'light', label: 'Light' },
    { value: 'light-green', label: 'Light green' },
    { value: 'solarized-light', label: 'Solarized Light' },
    { value: 'gruvbox-light', label: 'Gruvbox Light' },
    { value: 'github-light', label: 'GitHub Light' },
    { value: 'catppuccin-latte', label: 'Catppuccin Latte' },
    { value: 'high-contrast', label: 'High contrast' },
  ] },
  { group: 'Dark', themes: [
    { value: 'dark', label: 'Dark' },
    { value: 'nord', label: 'Nord' },
    { value: 'solarized-dark', label: 'Solarized Dark' },
    { value: 'dracula', label: 'Dracula' },
    { value: 'tokyo-night', label: 'Tokyo Night' },
    { value: 'github-dark', label: 'GitHub Dark' },
    { value: 'gruvbox-dark', label: 'Gruvbox Dark' },
    { value: 'catppuccin-mocha', label: 'Catppuccin Mocha' },
  ] },
];

const KEY = 'stdf-tools:theme';
const known = new Set(THEME_GROUPS.flatMap((g) => g.themes.map((t) => t.value)));

export function getTheme() {
  try {
    const v = localStorage.getItem(KEY);
    return known.has(v) ? v : 'auto';
  } catch { return 'auto'; }
}

function syncChrome() {
  const meta = document.querySelector('meta[name="theme-color"]');
  const c = getComputedStyle(document.documentElement).getPropertyValue('--bg-bar').trim();
  if (meta && c) meta.setAttribute('content', c);
}

export function setTheme(theme) {
  const root = document.documentElement;
  if (theme === 'auto') root.removeAttribute('data-theme'); else root.setAttribute('data-theme', theme);
  try { localStorage.setItem(KEY, theme); } catch { /* the choice then lasts until the page is closed */ }
  syncChrome();
}

// Fill the picker, apply the saved theme and follow the system's light/dark switch while on Auto.
export function initTheme(select) {
  for (const g of THEME_GROUPS) {
    const og = document.createElement('optgroup');
    og.label = g.group;
    for (const t of g.themes) {
      const o = document.createElement('option');
      o.value = t.value;
      o.textContent = t.label;
      og.append(o);
    }
    select.append(og);
  }
  select.value = getTheme();
  setTheme(select.value);
  select.addEventListener('change', () => setTheme(select.value));
  if (typeof matchMedia === 'function') matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => { if (getTheme() === 'auto') syncChrome(); });
}
