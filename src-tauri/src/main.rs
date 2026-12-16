//! The desktop app: the page in `web/` in its own window, with the engine run natively rather than as WebAssembly. The
//! page sends the same messages it sends its worker in a browser, and `stdf_tools::session` answers them. The rest of
//! this file is what a webview cannot do: choosing and reading files by path, and saving them.
//!
//! The page can only read files the person chose in the dialog or dropped on the window.

// No console window beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod files;
mod window;

use files::LastDirs;
use percent_encoding::percent_decode_str;
use serde::Serialize;
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Where the last panic happened, for the message the page shows and keeps: a release build on Windows has no console.
static PANIC: Mutex<String> = Mutex::new(String::new());
use stdf_tools::session::Session;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{DragDropEvent, Emitter, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
struct App {
    session: Arc<Mutex<Session>>,
    /// The files the page may read.
    chosen: Mutex<HashSet<PathBuf>>,
    last_dirs: Mutex<LastDirs>,
    window: Mutex<window::Keeper>,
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
    let mut dialog = app.dialog().file();
    if let Some((label, ext)) = files::save_filter(&name) {
        dialog = dialog.add_filter(label, &[ext.as_str()]);
    }
    if let Some(dir) = app.state::<App>().last_dirs.lock().unwrap_or_else(|e| e.into_inner()).get("save") {
        dialog = dialog.set_directory(dir);
    }
    let Some(path) = dialog.set_file_name(name).blocking_save_file() else {
        return Ok(false);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    app.state::<App>().last_dirs.lock().unwrap_or_else(|e| e.into_inner()).remember("save", &path);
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
    .map_err(|e| {
        let at = PANIC.lock().unwrap_or_else(|e| e.into_inner()).clone();
        format!("the engine stopped: {e} {at}")
    })?
}

/// Choose files in the system's dialog. Async so that the blocking dialog is not opened on the main thread.
#[tauri::command]
async fn pick_files(handle: tauri::AppHandle) -> Result<Vec<Chosen>, String> {
    let app = handle.state::<App>();
    let types = files::both_cases(&["stdf", "std", "atdf", "atd", "gz", "bz2", "zip"]);
    let types: Vec<&str> = types.iter().map(String::as_str).collect();
    let mut dialog = handle.dialog().file().add_filter("STDF and ATDF files", &types).add_filter("All files", &["*"]);
    if let Some(dir) = app.last_dirs.lock().unwrap_or_else(|e| e.into_inner()).get("open") {
        dialog = dialog.set_directory(dir);
    }
    let picked: Vec<PathBuf> = dialog.blocking_pick_files().unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).collect();
    if let Some(first) = picked.first() {
        app.last_dirs.lock().unwrap_or_else(|e| e.into_inner()).remember("open", first);
    }
    Ok(allow(&app, picked))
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

/// What a drop on the window gave the page, and anything to tell the person about it.
#[derive(Clone, Serialize)]
struct Dropped {
    files: Vec<Chosen>,
    note: Option<String>,
}

/// Remove the GTK and locale variables a snap package (the snap build of VS Code, for one) gives the programs started
/// from its terminal. They point GTK at libraries inside the snap, built against another system, and the app would stop
/// before its window appeared. This runs first, while there is only one thread to read the environment.
#[cfg(target_os = "linux")]
fn strip_snap_variables() {
    if std::env::var_os("SNAP").is_none() {
        return;
    }
    for var in ["GTK_PATH", "GTK_EXE_PREFIX", "GDK_PIXBUF_MODULE_FILE", "GDK_PIXBUF_MODULEDIR", "GIO_MODULE_DIR", "GTK_IM_MODULE_FILE", "LOCPATH"] {
        std::env::remove_var(var);
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    strip_snap_variables();

    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(l) = info.location() {
            *PANIC.lock().unwrap_or_else(|e| e.into_inner()) = format!("(at {}:{})", l.file(), l.line());
        }
        print(info);
    }));

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(App::default())
        .setup(|app| {
            if let Ok(dir) = app.path().app_config_dir() {
                let state = app.state::<App>();
                *state.last_dirs.lock().unwrap_or_else(|e| e.into_inner()) = LastDirs::read(dir.join("last-dirs.json"));
                let keeper = window::Keeper::read(dir.join("window.json"));
                if let Some(w) = app.get_webview_window("main") {
                    keeper.restore(&w);
                }
                *state.window.lock().unwrap_or_else(|e| e.into_inner()) = keeper;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Resized(_) | WindowEvent::CloseRequested { .. }) {
                if let Some(w) = window.get_webview_window(window.label()) {
                    window.state::<App>().window.lock().unwrap_or_else(|e| e.into_inner()).note(&w);
                }
            }
            if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
                let app = window.state::<App>();
                if let Some(first) = paths.first() {
                    app.last_dirs.lock().unwrap_or_else(|e| e.into_inner()).remember("open", first);
                }
                // Searching a folder can take a while on a network share, so not on the window's own thread.
                let (window, paths) = (window.clone(), paths.clone());
                let _ = window.emit("files-dropping", ());
                tauri::async_runtime::spawn_blocking(move || {
                    let (found, note) = files::expand(&paths);
                    let files = allow(&window.state::<App>(), found);
                    let _ = window.emit("files-dropped", Dropped { files, note });
                });
            }
        })
        .invoke_handler(tauri::generate_handler![engine, pick_files, read_slice, save_file])
        .build(tauri::generate_context!())
        .expect("error while starting stdf-tools")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<App>().window.lock().unwrap_or_else(|e| e.into_inner()).write();
            }
        });
}
