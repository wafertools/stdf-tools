// Runs the repair off the page's thread. The WebAssembly module and every result stay here; the page asks for pieces.
import init, { repair } from './pkg/stdf_repair.js';

const ready = init();
const results = new Map();

self.onmessage = async (e) => {
  const m = e.data;
  try {
    await ready;
    if (m.type === 'repair') {
      const t0 = performance.now();
      const r = repair(m.name, new Uint8Array(m.buf), m.opts.format, m.opts.to, m.opts.synthesise, m.opts.dropUnknown, m.opts.dropUnclosed, m.opts.addAtr, Math.floor(Date.now() / 1000));
      results.set(m.id, r);
      self.postMessage({
        type: 'repaired', id: m.id, exit: r.exit_code(), fatal: r.fatal() ?? null, pieces: r.piece_count(),
        ext: r.extension(), report: JSON.parse(r.report_json()), seconds: (performance.now() - t0) / 1000,
      });
    } else if (m.type === 'records') {
      const r = results.get(m.id);
      self.postMessage({ type: 'records', id: m.id, req: m.req, data: JSON.parse(r.records_json(m.piece, m.from, m.count)) });
    } else if (m.type === 'piece') {
      const bytes = results.get(m.id).piece(m.piece);
      self.postMessage({ type: 'piece', id: m.id, req: m.req, bytes }, [bytes.buffer]);
    } else if (m.type === 'text') {
      self.postMessage({ type: 'text', id: m.id, req: m.req, text: results.get(m.id).report_text() });
    } else if (m.type === 'free') {
      results.get(m.id)?.free();
      results.delete(m.id);
    }
  } catch (err) {
    self.postMessage({ type: 'error', id: m.id, req: m.req, message: String(err && err.message || err) });
  }
};
