//! The window's size and whether it was maximised, from one run to the next. Position is left to the system (Wayland
//! does not let an app choose it anyway).
//!
//! On Linux the size is GTK's own. The size Tauri reports there includes the title bar and shadow that GTK draws, so
//! giving it back at the next start would make the window a little larger every time.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{LogicalSize, WebviewWindow};

/// In logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

#[derive(Default)]
pub struct Keeper {
    file: Option<PathBuf>,
    shape: Option<Shape>,
}

impl Keeper {
    pub fn read(file: PathBuf) -> Keeper {
        let shape = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Shape>(&b).ok()).filter(|s| s.width >= 1.0 && s.height >= 1.0);
        Keeper { file: Some(file), shape }
    }

    pub fn restore(&self, window: &WebviewWindow) {
        let Some(s) = self.shape else { return };
        let _ = window.set_size(LogicalSize::new(s.width, s.height));
        if s.maximized {
            let _ = window.maximize();
        }
    }

    /// Note the window as it is now. A maximised window keeps the size it had before, to go back to.
    pub fn note(&mut self, window: &WebviewWindow) {
        let maximized = window.is_maximized().unwrap_or(false);
        if window.is_minimized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
            return;
        }
        let kept = self.shape.filter(|_| maximized).map(|s| (s.width, s.height));
        let Some((width, height)) = kept.or_else(|| size_of(window)) else { return };
        self.shape = Some(Shape { width, height, maximized });
    }

    pub fn write(&self) {
        let (Some(file), Some(shape)) = (&self.file, self.shape) else { return };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec(&shape) {
            let _ = std::fs::write(file, json);
        }
    }
}

#[cfg(target_os = "linux")]
fn size_of(window: &WebviewWindow) -> Option<(f64, f64)> {
    use gtk::prelude::GtkWindowExt;
    let (w, h) = window.gtk_window().ok()?.size();
    Some((w.into(), h.into()))
}

#[cfg(not(target_os = "linux"))]
fn size_of(window: &WebviewWindow) -> Option<(f64, f64)> {
    let s = window.inner_size().ok()?.to_logical::<f64>(window.scale_factor().ok()?);
    Some((s.width, s.height))
}
