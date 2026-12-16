//! The browser build: one `Session`, called from the page's worker (see `web/worker.js`).

use crate::session::{Reply, Session};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Engine {
    session: Session,
}

/// A reply: JSON, and the files it returns, each copied out when asked for.
#[wasm_bindgen]
pub struct Answer {
    reply: Reply,
}

#[wasm_bindgen]
impl Answer {
    pub fn json(&self) -> String {
        self.reply.json.clone()
    }
    pub fn count(&self) -> usize {
        self.reply.blobs.len()
    }
    pub fn take(&mut self, i: usize) -> Vec<u8> {
        std::mem::take(&mut self.reply.blobs[i])
    }
}

#[wasm_bindgen]
impl Engine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Engine {
        console_error_panic_hook::set_once();
        Engine { session: Session::new() }
    }

    /// See `session`. `data` is the file for `load` and `unzip`, and empty otherwise.
    pub fn handle(&mut self, request: &str, data: Vec<u8>) -> Result<Answer, String> {
        self.session.handle(request, data).map(|reply| Answer { reply })
    }
}
