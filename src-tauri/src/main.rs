//! The desktop app: the page in `web/` in its own window, with the engine run natively rather than as WebAssembly. The
//! page sends the same messages it sends its worker in a browser, and `stdf_tools::session` answers them. The rest of
//! this file is what a webview cannot do: choosing and reading files by path, and saving them.
//!
//! The page can only read files the person chose in the dialog or dropped on the window.

// No console window beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use percent_encoding::percent_decode_str;
use serde::Serialize;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use stdf_tools::session::Session;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{DragDropEvent, Emitter, Manager, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
struct App {
    session: Arc<Mutex<Session>>,
    /// The files the page may read.
    chosen: Mutex<HashSet<PathBuf>>,
}

#[derive(Clone, Serialize)]
struct Chosen {
    path: String,
    name: String,
    size: u64,
}

/// Note that the page may read these files, and describe them to it. Folders are left out.
fn allow(app: &App, paths: impl IntoIterator<Item = PathBuf>) -> Vec<Chosen> {
    let mut chosen = app.chosen.lock().unwrap_or_else(|e| e.into_inner());
    paths
        .into_iter()
        .filter_map(|p| {
            let meta = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
            let path = p.to_str()?.to_string();
            let name = p.file_name()?.to_string_lossy().into_owned();
            chosen.insert(p);
            Some(Chosen { path, name, size: meta.len() })
        })
        .collect()
}

fn allowed(app: &App, path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    if app.chosen.lock().unwrap_or_else(|e| e.into_inner()).contains(p) {
        Ok(p.to_path_buf())
    } else {
        Err(format!("{path} was not chosen in this app"))
    }
}

/// Ask where to save, suggesting `name`, and write the bytes there. `false` when the dialog is closed.
fn save(app: &tauri::AppHandle, name: String, bytes: &[u8]) -> Result<bool, String> {
    let Some(path) = app.dialog().file().set_file_name(name).blocking_save_file() else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(true)
}

/// One request for the engine. The body is the length of the JSON (four bytes, little-endian), the JSON, then any file
/// bytes. A `path` in the request is read here instead. With `saveAs`, a file in the reply is saved rather than sent.
/// The reply is framed the same way, with each file in it led by its own length.
#[tauri::command]
async fn engine(handle: tauri::AppHandle, request: Request<'_>) -> Result<Response, String> {
    let InvokeBody::Raw(body) = request.body() else {
        return Err("no request".into());
    };
    let len = body.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or("no request")?;
    let json = std::str::from_utf8(body.get(4..4 + len).ok_or("the request is cut short")?).map_err(|e| e.to_string())?.to_string();
    let v: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
    let app = handle.state::<App>();
    let path = v["path"].as_str().map(|p| allowed(&app, p)).transpose()?;
    let data = body[4 + len..].to_vec();
    let session = app.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data = match path {
            Some(p) => std::fs::read(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?,
            None => data,
        };
        // A panic on one file leaves the others usable.
        let mut reply = session.lock().unwrap_or_else(|e| e.into_inner()).handle(&json, data)?;
        if let Some(name) = v["saveAs"].as_str() {
            for bytes in std::mem::take(&mut reply.blobs) {
                save(&handle, name.to_string(), &bytes)?;
            }
        }
        let mut out = Vec::with_capacity(8 + reply.json.len() + reply.blobs.iter().map(|b| b.len() + 4).sum::<usize>());
        out.extend((reply.json.len() as u32).to_le_bytes());
        out.extend(reply.json.as_bytes());
        for b in reply.blobs {
            out.extend(u32::try_from(b.len()).map_err(|_| "the file is too large to send to the window")?.to_le_bytes());
            out.extend(b);
        }
        Ok(Response::new(out))
    })
    .await
    .map_err(|e| format!("the engine stopped: {e}"))?
}

/// Choose files in the system's dialog. Async so that the blocking dialog is not opened on the main thread.
#[tauri::command]
async fn pick_files(handle: tauri::AppHandle) -> Result<Vec<Chosen>, String> {
    let picked = handle.dialog().file().blocking_pick_files().unwrap_or_default();
    Ok(allow(&handle.state::<App>(), picked.into_iter().filter_map(|p| p.into_path().ok())))
}

/// Part of a chosen file, for the view of the file as it was given.
#[tauri::command]
async fn read_slice(app: State<'_, App>, path: String, from: u64, to: u64) -> Result<Response, String> {
    let p = allowed(&app, &path)?;
    let mut f = std::fs::File::open(&p).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(from)).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    f.take(to.saturating_sub(from)).read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(Response::new(out))
}

/// Save bytes the page made (a report, a zip), suggesting the name in `x-file-name`.
#[tauri::command]
async fn save_file(handle: tauri::AppHandle, request: Request<'_>) -> Result<bool, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("no file contents".into());
    };
    let name = request
        .headers()
        .get("x-file-name")
        .and_then(|v| v.to_str().ok())
        .map(|v| percent_decode_str(v).decode_utf8_lossy().into_owned())
        .unwrap_or_default();
    save(&handle, name, bytes)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                let files = allow(&window.state::<App>(), paths.clone());
                let _ = window.emit("files-dropped", files);
            }
        })
        .invoke_handler(tauri::generate_handler![engine, pick_files, read_slice, save_file])
        .run(tauri::generate_context!())
        .expect("error while running stdf-tools");
}
