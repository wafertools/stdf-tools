// Runs the engine off the page's thread. The WebAssembly module and every result stay here; the page asks for pieces.
// What each request does is in src/session.rs, which the desktop app runs too: this file only carries messages.
import init, { Engine } from './pkg/stdf_tools.js';
import { shape } from './engine.js';

let engine = null;
const ready = init().then(() => { engine = new Engine(); });
const NONE = new Uint8Array();

self.onmessage = async (e) => {
  const { buf, req, ...m } = e.data;
  try {
    await ready;
    const answer = engine.handle(JSON.stringify({ ...m, now: Math.floor(Date.now() / 1000) }), buf ? new Uint8Array(buf) : NONE);
    const json = answer.json();
    const blobs = Array.from({ length: answer.count() }, (_, i) => answer.take(i));
    answer.free();
    if (m.type === 'free') return; // nothing waits for it, and a reply could answer another request for the file
    self.postMessage(shape(json, blobs, req, m.id), blobs.map((b) => b.buffer));
  } catch (err) {
    self.postMessage({ type: 'error', id: m.id, req, message: String((err && err.message) || err) });
  }
};
