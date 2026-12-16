// How the page reaches the engine. In a browser it is a worker running the WebAssembly module; in the desktop app it is
// the same Rust, run natively. Both answer the same messages (src/session.rs), so the page does not care which it has.

// A reply as the page reads it: the JSON, with the files that came beside it.
export function shape(json, blobs, req, id) {
  const out = { ...JSON.parse(json), req, id };
  if (out.type === 'unzipped') out.files = blobs.map((b, i) => ({ name: out.names[i], buf: b.buffer }));
  else if (blobs.length) out.bytes = blobs[0];
  return out;
}

export function createEngine(desktop) {
  if (!desktop) return new Worker('./worker.js', { type: 'module' });
  // One request at a time, in the order sent, as a worker would take them.
  let queue = Promise.resolve();
  const engine = {
    onmessage: null,
    onerror: null,
    postMessage(message) {
      queue = queue.then(async () => {
        const { buf, req, ...m } = message;
        try {
          const json = new TextEncoder().encode(JSON.stringify({ ...m, now: Math.floor(Date.now() / 1000) }));
          const data = buf ? new Uint8Array(buf) : new Uint8Array();
          const body = new Uint8Array(4 + json.length + data.length);
          new DataView(body.buffer).setUint32(0, json.length, true);
          body.set(json, 4);
          body.set(data, 4 + json.length);
          const reply = await desktop.core.invoke('engine', body);
          if (m.type === 'free') return; // nothing waits for it, and a reply could answer another request for the file
          const view = new DataView(reply);
          let at = 4 + view.getUint32(0, true);
          const head = new TextDecoder().decode(new Uint8Array(reply, 4, at - 4));
          const blobs = [];
          while (at < reply.byteLength) {
            const n = view.getUint32(at, true);
            blobs.push(new Uint8Array(reply.slice(at + 4, at + 4 + n)));
            at += 4 + n;
          }
          engine.onmessage({ data: shape(head, blobs, req, m.id) });
        } catch (err) {
          engine.onmessage({ data: { type: 'error', req, id: m.id, message: String((err && err.message) || err) } });
        }
      });
    },
  };
  return engine;
}

// A file the desktop app was given by its path. It offers the parts of `File` the page uses; its bytes stay with the app
// until a view asks for some of them.
export function pathFile(desktop, { path, name, size }) {
  return {
    path, name, size,
    slice: (from, to) => ({ arrayBuffer: () => desktop.core.invoke('read_slice', { path, from, to: Math.min(to, size) }) }),
  };
}
