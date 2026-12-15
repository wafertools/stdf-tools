// Measures every colour theme in web/themes.css: text, accent and status colours against the grounds they are painted on
// (WCAG 2.1 AA: 4.5:1 for text), borders and button edges against the page (3:1), and the theme list against the picker's.
// A check that cannot fire passes for ever, so a theme block that is missing or has an unreadable colour fails the test.
//
// Run: node themes.test.mjs

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const web = resolve(dirname(fileURLToPath(import.meta.url)), '../../web');
const css = readFileSync(join(web, 'themes.css'), 'utf8');
const js = readFileSync(join(web, 'theme.js'), 'utf8');

// Token blocks by theme name: :root[data-theme="x"] { ... }, the first block (also the default) being dark.
const themes = new Map();
for (const m of css.matchAll(/:root(?:,\s*:root)?\[data-theme="([a-z-]+)"\]\s*\{([^}]*)\}/g)) themes.set(m[1], Object.fromEntries([...m[2].matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)].map((x) => [x[1], x[2].trim()])));
const auto = css.match(/:root:not\(\[data-theme\]\)\s*\{([^}]*)\}/);
assert.ok(auto, 'the Auto-on-a-light-system block is missing');
themes.set('auto (light half)', Object.fromEntries([...auto[1].matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)].map((x) => [x[1], x[2].trim()])));

function rgb(hex, where) {
  const h = String(hex).replace('#', '');
  const f = h.length === 3 ? [...h].map((c) => c + c).join('') : h;
  assert.ok(/^[0-9a-f]{6}$/i.test(f), `${where}: cannot read the colour ${hex}`);
  return [0, 2, 4].map((i) => parseInt(f.slice(i, i + 2), 16) / 255);
}
const lin = (c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const lum = (c) => 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
const ratio = (a, b, where) => { const [x, y] = [lum(rgb(a, where)), lum(rgb(b, where))]; return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };

const GROUNDS = ['--bg', '--bg-bar', '--bg-in'];
// [foreground token, ground tokens, minimum]
const PAIRS = [
  ['--text', [...GROUNDS, '--bg-field', '--bg-hover', '--bg-selected'], 4.5],
  ['--text2', GROUNDS, 4.5],
  ['--text3', GROUNDS, 4.5],
  ['--accent', [...GROUNDS, '--bg-hover', '--bg-selected'], 4.5],
  ['--ok', ['--bg', '--bg-in'], 4.5],
  ['--warn', ['--bg', '--bg-in', '--warn-bg'], 4.5],
  ['--err', ['--bg', '--bg-in'], 4.5],
  ['--btn-text', ['--btn'], 4.5],
  ['--text', ['--mark'], 4.5],
  ['--line', ['--bg', '--bg-in', '--bg-field'], 3],
];

test('every theme in the picker has a colour block, and the other way round', () => {
  const listed = [...js.matchAll(/value: '([a-z-]+)'/g)].map((m) => m[1]).filter((v) => v !== 'auto');
  assert.equal(listed.length, 15);
  for (const t of listed) assert.ok(themes.has(t), `${t} is in the picker but has no colour block`);
  for (const t of themes.keys()) if (!t.startsWith('auto')) assert.ok(listed.includes(t), `${t} has a colour block but is not in the picker`);
});

for (const [name, tok] of themes) {
  test(`${name}: text, accent, status colours and borders are readable`, () => {
    for (const [fg, grounds, min] of PAIRS) {
      assert.ok(tok[fg], `${name}: ${fg} is not defined`);
      for (const g of grounds) {
        assert.ok(tok[g], `${name}: ${g} is not defined`);
        const r = ratio(tok[fg], tok[g], `${name} ${fg} on ${g}`);
        assert.ok(r >= min, `${name}: ${fg} ${tok[fg]} on ${g} ${tok[g]} is ${r.toFixed(2)}:1, under ${min}:1`);
      }
    }
  });
}
