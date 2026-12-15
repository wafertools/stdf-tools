// Builds a small STDF file (little-endian) of one lot: wafers of parts with two parametric results each. Every fourth part fails.
// Enough to try split and merge; not a model of real tester output.
const u1 = (v) => [v & 255];
const u2 = (v) => [v & 255, (v >> 8) & 255];
const i2 = u2;
const u4 = (v) => [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255];
const r4 = (v) => [...new Uint8Array(new Float32Array([v]).buffer)];
const cn = (s) => [s.length, ...Buffer.from(s)];
const rec = (typ, sub, body) => [...u2(body.length), typ, sub, ...body];

export function lotFile(lot, wafers) {
  const out = [];
  out.push(rec(0, 10, [...u1(2), ...u1(4)]));
  out.push(rec(1, 10, [...u4(1700000000), ...u4(1700000300), ...u1(1), 80, 32, 32, ...u2(65535), 32, ...[lot, 'PART', 'node', 'tester', 'job'].flatMap(cn), ...Array(25).fill(0)]));
  out.push(rec(2, 30, [...r4(200), ...r4(5), ...r4(4), ...u1(3), 68, ...i2(0), ...i2(0), 82, 68]));
  let total = 0, good = 0, hard1 = 0, hard3 = 0;
  wafers.forEach(([id, n], wi) => {
    out.push(rec(2, 10, [...u1(1), ...u1(255), ...u4(1700000300 + wi * 1000), ...cn(id)]));
    let wgood = 0;
    for (let i = 0; i < n; i++) {
      const fail = i % 4 === 3;
      out.push(rec(5, 10, [...u1(1), ...u1(1 + (i % 2))]));
      for (let t = 0; t < 2; t++) {
        out.push(rec(15, 10, [...u4(100 + t), ...u1(1), ...u1(1 + (i % 2)), ...u1(fail && t === 0 ? 0x80 : 0), ...u1(0), ...r4(1.5 + i), ...cn(''), ...cn(''), ...u1(2), 0, 0, 0, ...r4(0), ...r4(3), ...cn('V')]));
      }
      out.push(rec(5, 20, [...u1(1), ...u1(1 + (i % 2)), ...u1(fail ? 8 : 0), ...u2(2), ...u2(fail ? 3 : 1), ...u2(fail ? 30 : 10), ...i2(i), ...i2(wi), ...u4(100), ...cn(`${id}-${i}`), ...cn(''), ...cn('')]));
      if (fail) hard3++; else { hard1++; wgood++; }
    }
    total += n; good += wgood;
    out.push(rec(2, 20, [...u1(1), ...u1(255), ...u4(1700000900 + wi * 1000), ...u4(n), ...u4(0xffffffff), ...u4(0xffffffff), ...u4(wgood), ...u4(0xffffffff), ...cn(id)]));
  });
  out.push(rec(10, 30, [...u1(255), ...u1(255), 80, ...u4(100), ...u4(total), ...u4(Math.floor(total / 4)), ...u4(0), ...cn('t100')]));
  for (const [sub, bin, cnt, pf] of [[40, 1, hard1, 80], [40, 3, hard3, 70], [50, 10, hard1, 80], [50, 30, hard3, 70]]) {
    out.push(rec(1, sub, [...u1(255), ...u1(255), ...u2(bin), ...u4(cnt), pf, ...cn(pf === 80 ? 'pass' : 'fail')]));
  }
  out.push(rec(1, 30, [...u1(255), ...u1(255), ...u4(total), ...u4(0xffffffff), ...u4(0xffffffff), ...u4(good), ...u4(0xffffffff)]));
  out.push(rec(1, 20, [...u4(1700009000), 32]));
  return Buffer.from(out.flat());
}
