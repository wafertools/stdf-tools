// Runs the repair off the page's thread. The WebAssembly module and every result stay here; the page asks for pieces.
import init, { repair, inspect, unzip, Combiner } from './pkg/stdf_tools.js';

let combiner = null;
// The files a split or a merge made, by key ('split:ID' or 'merge'), until the next one replaces them.
const made = new Map();
const ready = init().then(() => { combiner = new Combiner(); });
const results = new Map();
// The bytes of each loaded file, kept here so a tab can act on a file without the page sending it again.
const loaded = new Map();
// The CSV tables made for each file, kept until the file's repaired version changes.
const exported = new Map();
const dropExport = (id) => { exported.get(id)?.free(); exported.delete(id); };

function describe(t) {
  return { files: Array.from({ length: t.count() }, (_, i) => ({ name: t.name(i), parts: t.parts(i), wafers: t.wafers(i), size: t.size(i) })), notes: JSON.parse(t.notes()) };
}

function summary(id, r, extra = {}) {
  const sizes = Array.from({ length: r.piece_count() }, (_, i) => r.piece_size(i));
  return {
    type: 'repaired', id, exit: r.exit_code(), fatal: r.fatal() ?? null, pieces: r.piece_count(), sizes,
    ext: r.extension(), report: JSON.parse(r.report_json()), edited: r.edited(), ...extra,
  };
}

self.onmessage = async (e) => {
  const m = e.data;
  try {
    await ready;
    if (m.type === 'unzip') {
      const z = unzip(new Uint8Array(m.buf));
      const files = Array.from({ length: z.count() }, (_, i) => ({ name: z.name(i), buf: z.bytes(i).buffer }));
      const out = { type: 'unzipped', req: m.req, files, skipped: z.skipped() };
      z.free();
      self.postMessage(out, files.map((f) => f.buf));
    } else if (m.type === 'load') {
      const bytes = new Uint8Array(m.buf);
      loaded.set(m.id, { name: m.name, bytes });
      const t0 = performance.now();
      const s = inspect(m.name, bytes, 'auto');
      const out = { type: 'loaded', id: m.id, req: m.req, info: JSON.parse(s.json()), text: s.text(), seconds: (performance.now() - t0) / 1000 };
      s.free();
      self.postMessage(out);
    } else if (m.type === 'repair') {
      const t0 = performance.now();
      const src = loaded.get(m.id);
      results.get(m.id)?.free();
      dropExport(m.id);
      const r = repair(src.name, src.bytes, m.opts.format, m.opts.to, m.opts.synthesise, m.opts.dropUnknown, m.opts.dropUnclosed, !!m.opts.addSummaries, m.opts.addAtr, Math.floor(Date.now() / 1000));
      results.set(m.id, r);
      self.postMessage({ ...summary(m.id, r, { seconds: (performance.now() - t0) / 1000 }), req: m.req });
    } else if (m.type === 'records') {
      const r = results.get(m.id);
      self.postMessage({ type: 'records', id: m.id, req: m.req, data: JSON.parse(r.records_json(m.piece, m.from, m.count, !!m.edit)) });
    } else if (m.type === 'types') {
      self.postMessage({ type: 'types', id: m.id, req: m.req, data: JSON.parse(results.get(m.id).record_types(m.piece)) });
    } else if (m.type === 'found') {
      const r = results.get(m.id);
      const s = JSON.parse(r.search(m.piece, m.kind, m.text));
      self.postMessage({ type: 'found', id: m.id, req: m.req, data: JSON.parse(r.found_json(m.piece, m.from, m.count, !!m.edit)), capped: s.capped });
    } else if (m.type === 'piece') {
      const bytes = results.get(m.id).piece(m.piece);
      self.postMessage({ type: 'piece', id: m.id, req: m.req, bytes }, [bytes.buffer]);
    } else if (m.type === 'text') {
      self.postMessage({ type: 'text', id: m.id, req: m.req, text: results.get(m.id).report_text() });
    } else if (m.type === 'validate') {
      const out = JSON.parse(results.get(m.id).validate_edit(m.piece, m.index, m.field, m.kind, m.text));
      self.postMessage({ type: 'validated', id: m.id, req: m.req, ...out });
    } else if (m.type === 'apply') {
      const r = results.get(m.id);
      dropExport(m.id);
      const t0 = performance.now();
      r.apply_edits(m.piece, m.edits, m.opts.synthesise, m.opts.dropUnknown, m.opts.dropUnclosed, !!m.opts.addSummaries, m.opts.addAtr, Math.floor(Date.now() / 1000));
      self.postMessage({ ...summary(m.id, r, { seconds: (performance.now() - t0) / 1000 }), req: m.req });
    } else if (m.type === 'revert') {
      const r = results.get(m.id);
      dropExport(m.id);
      r.revert();
      self.postMessage({ ...summary(m.id, r, { seconds: 0 }), req: m.req });
    } else if (m.type === 'export') {
      dropExport(m.id);
      const t = results.get(m.id).export_csv(m.tables.join(','), m.maxBytes);
      exported.set(m.id, t);
      const n = t.count();
      self.postMessage({ type: 'exported', id: m.id, req: m.req, tables: Array.from({ length: n }, (_, i) => ({ name: t.name(i), rows: t.rows(i), size: t.size(i) })) });
    } else if (m.type === 'export-preview') {
      const t = exported.get(m.id);
      const i = Array.from({ length: t.count() }, (_, k) => t.name(k)).indexOf(m.table);
      self.postMessage({ type: 'export-preview', id: m.id, req: m.req, text: t.preview(i, m.lines) });
    } else if (m.type === 'export-bytes') {
      const t = exported.get(m.id);
      const i = Array.from({ length: t.count() }, (_, k) => t.name(k)).indexOf(m.table);
      const bytes = t.bytes(i);
      self.postMessage({ type: 'export-bytes', id: m.id, req: m.req, bytes }, [bytes.buffer]);
    } else if (m.type === 'combine-add') {
      // Splitting and merging work on the repaired records, which are held here until the file is removed.
      if (!combiner.has(m.id)) combiner.add(m.id, loaded.get(m.id).name, loaded.get(m.id).bytes);
      self.postMessage({ type: 'combine-added', id: m.id, req: m.req });
    } else if (m.type === 'split') {
      made.get(`split:${m.id}`)?.free();
      const t = combiner.split(m.id, m.by, m.to || '', Math.floor(Date.now() / 1000));
      made.set(`split:${m.id}`, t);
      self.postMessage({ type: 'made', req: m.req, ...describe(t) });
    } else if (m.type === 'merge-check') {
      self.postMessage({ type: 'merge-checked', req: m.req, check: JSON.parse(combiner.merge_check(new Uint32Array(m.ids))) });
    } else if (m.type === 'merge') {
      made.get('merge')?.free();
      const t = combiner.merge(new Uint32Array(m.ids), m.to || '', Math.floor(Date.now() / 1000), m.name || '');
      made.set('merge', t);
      self.postMessage({ type: 'made', req: m.req, ...describe(t) });
    } else if (m.type === 'made-bytes') {
      const bytes = made.get(m.key).bytes(m.i);
      self.postMessage({ type: 'made-bytes', req: m.req, bytes }, [bytes.buffer]);
    } else if (m.type === 'free') {
      combiner.remove(m.id);
      made.get(`split:${m.id}`)?.free();
      made.delete(`split:${m.id}`);
      results.get(m.id)?.free();
      results.delete(m.id);
      dropExport(m.id);
      loaded.delete(m.id);
    }
  } catch (err) {
    self.postMessage({ type: 'error', id: m.id, req: m.req, message: String((err && err.message) || err) });
  }
};
