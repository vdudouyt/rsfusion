// The Qt5 FFI bindings and the thread-local active view/tree are the crate's
// unsafe boundary. Everywhere else is checked with `unsafe_code = "deny"`.
#![allow(unsafe_code)]

use crate::menu::MenuItem;
use crate::shortcut::Shortcut;
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate};
use crate::types::{QueryKind, WindowHandle};
use std::cell::Cell;
use std::path::PathBuf;

pub mod active;
#[cfg(target_os = "macos")]
pub mod appkit;
pub mod dummy;
#[cfg(target_os = "ios")]
pub mod ios;
#[cfg(all(target_os = "linux", rsfusion_qt5))]
pub mod qt5;
#[cfg(target_os = "windows")]
pub mod winapi;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsgBoxKind {
    Info,
    Warning,
    Error,
}

pub trait Services {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>);
    fn pull_updates(&mut self) -> Vec<OutboundUpdate>;
    fn process_events(&mut self);
    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32);
    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str);
    fn confirm(&mut self, title: &str, msg: &str) -> bool;
    fn open_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf>;
    fn save_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf>;
    fn pick_directory_dialog(&mut self, title: &str) -> Option<PathBuf>;
    fn set_clipboard_text(&mut self, text: &str);
    /// The clipboard's text, or `None` when it holds no text.
    fn get_clipboard_text(&mut self) -> Option<String>;
    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize>;
    /// Open a native colour chooser seeded with `initial`.
    fn color_dialog(&mut self, initial: crate::types::Color) -> Option<crate::types::Color>;
    /// Open a native font chooser seeded with `initial`.
    fn font_dialog(&mut self, initial: crate::types::Font) -> Option<crate::types::Font>;
    /// A one-line text prompt. `password` masks the input.
    fn input_text(
        &mut self,
        title: &str,
        label: &str,
        initial: &str,
        password: bool,
    ) -> Option<String>;
    /// An integer prompt.
    fn input_int(
        &mut self,
        title: &str,
        label: &str,
        initial: i64,
        min: i64,
        max: i64,
        step: i64,
    ) -> Option<i64>;
    /// A floating-point prompt.
    fn input_double(
        &mut self,
        title: &str,
        label: &str,
        initial: f64,
        min: f64,
        max: f64,
        decimals: i32,
    ) -> Option<f64>;
    /// Choose an entry from `items`, returning its index.
    fn input_item(
        &mut self,
        title: &str,
        label: &str,
        items: &[String],
        current: usize,
        editable: bool,
    ) -> Option<usize>;
    /// Open a native progress dialog and return its handle.
    fn progress_dialog_open(
        &mut self,
        title: &str,
        label: &str,
        min: i64,
        max: i64,
        cancelable: bool,
    ) -> u64;
    fn progress_dialog_set_value(&mut self, id: u64, value: i64, label: &str);
    fn progress_dialog_cancelled(&self, id: u64) -> bool;
    fn progress_dialog_close(&mut self, id: u64) -> bool;
    fn window_handle(&self) -> WindowHandle;
    /// The active Qt style's object name (`"fusion"`, `"breeze"`, …). Backends
    /// without a style report `"unknown"`.
    fn style_name(&self) -> String {
        "unknown".to_string()
    }
    /// The size a button with this text/icon/flat configuration would ask for
    /// under the active style. Backends without native widgets return a
    /// conservative default.
    fn natural_button_size(
        &self,
        _text: Option<&str>,
        _icon: Option<&str>,
        _icon_size: i32,
        _flat: bool,
    ) -> (i32, i32) {
        (100, 24)
    }

    /// The resolved OS palette and default fonts. Backends override this with
    /// the platform's own theme where practical; the default is the light
    /// fallback used by headless/dummy backends.
    fn theme(&self) -> crate::theme::Theme {
        crate::theme::Theme::light()
    }

    /// A resolver that can refresh the cached theme from the OS without
    /// borrowing the backend. Native backends return a platform function;
    /// headless/custom backends keep their initial snapshot.
    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> {
        None
    }

    /// Backend-free text measurement callbacks installed into `Canvas` for the
    /// duration of a run. Native ports return static font-engine functions;
    /// headless/custom backends leave it `None` for deterministic fallback.
    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        None
    }

    /// Measure text in `font` for self-drawn canvas drawing. Backends implement
    /// this with their real font engine; the default keeps headless backends
    /// working with deterministic metrics.
    fn measure_text(&self, font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
        let metrics = crate::canvas::FontMetrics::fallback(font);
        let char_w = if font.family.eq_ignore_ascii_case("monospace") {
            (font.size.max(12) * 8 / 14).max(1)
        } else {
            (font.size.max(12) * 7 / 12).max(1)
        };
        (text.chars().count() as i32 * char_w, metrics.height)
    }

    /// Vertical metrics for a font selected on a canvas.
    fn font_metrics(&self, font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
        crate::canvas::FontMetrics::fallback(font)
    }
    /// Whether a layout with no expanding track shares surplus space among the
    /// non-expanding tracks anyway (the desktop `QLayout` behaviour). Mobile
    /// backends keep compact content at its natural size, aligned top/left in
    /// the window, instead of stretching every child to fill the screen.
    fn layout_shares_surplus_without_expanding(&self) -> bool {
        true
    }

    /// Whether tracks that do not expand may still shrink below their natural
    /// size toward their minimum size hints when content overflows the
    /// available space. Desktop backends keep them at their natural size; iOS
    /// allows the shrink so labels and buttons wrap or truncate inside the
    /// viewport instead of clipping off-screen.
    fn layout_shrinks_unexpanded_tracks(&self) -> bool {
        false
    }

    /// The client area of the window currently being laid out — the innermost
    /// one, so a modal dialog reports its own. `None` until the window is on
    /// screen and has a real size, in which case the declared size is used.
    fn content_size(&self) -> Option<(i32, i32)>;
    fn wake(&self);
    /// A `Send + Sync` wake handle for a worker thread. Unlike [`wake`](Self::wake),
    /// which runs on the UI thread and may inspect the backend, this handle only
    /// has to post the port's native wake-up event.
    fn waker(&self) -> crate::mpsc::Waker;
    /// Show the dialog window `id` modally and run it to completion. Returns
    /// true when the user accepted. The backend owns the nested event loop, so
    /// widget events (including the ones that call `end_modal`) are dispatched
    /// from inside this call.
    fn exec_modal(&mut self, id: EltId) -> bool;
    /// Dismiss the modal dialog currently running in `exec_modal`.
    fn end_modal(&mut self, accept: bool);
    /// Install shortcuts for `root`, parented to the window currently on top
    /// (the main window or the innermost dialog).
    fn install_shortcuts(&mut self, root: EltId, shortcuts: &[Shortcut]);
    /// Install a native menu bar across the top of the main window. A triggered
    /// action fires `Event::MenuAction(action)` on `root`.
    fn install_menu_bar(&mut self, root: EltId, entries: &[crate::menu::MenuBarEntry]);
    /// Install a native toolbar in the main window.
    fn install_tool_bar(&mut self, root: EltId, config: &crate::toolbar::ToolBarConfig);
    /// Install a native system-tray icon. Menu actions fire on `root`.
    fn install_tray_icon(&mut self, root: EltId, config: &crate::tray::TrayIconConfig);
    /// Quit the application.
    fn quit(&mut self);
}

pub trait Backend: Services {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut Self, EltId, Event) + 'static;
    fn unmask_event(&mut self, id: EltId, kind: EventKind);
    /// Put the main window on screen at its configured size. Separate from
    /// `run_event_loop` so a view's `oninit` can run against a window that is
    /// already visible, before any event is dispatched.
    fn show_window(&mut self);
    /// Apply the view's `icon=` to the native window and application. The
    /// default is a no-op, so headless backends and examples need no change.
    fn set_window_icon(&mut self, _name: &str) {}
    fn run_event_loop(&mut self);
}

thread_local! {
    static ACTIVE_SERVICES: Cell<Option<*mut dyn Services>> = const { Cell::new(None) };
    static ACTIVE_WINDOW: Cell<WindowHandle> = const { Cell::new(WindowHandle::NULL) };
}

pub fn set_active_services(s: Option<*mut dyn Services>) {
    ACTIVE_SERVICES.with(|c| c.set(s));
}

pub fn with_services<R>(f: impl FnOnce(&mut dyn Services) -> R) -> R {
    try_with_services(f).expect("no active backend")
}

/// Run `f` against the active backend if one is installed. Used by canvas
/// measurement so self-drawn widgets can query real metrics during `draw` and
/// still work in headless tests without a backend.
pub fn try_with_services<R>(f: impl FnOnce(&mut dyn Services) -> R) -> Option<R> {
    let ptr = ACTIVE_SERVICES.with(|c| c.get())?;
    Some(f(unsafe { &mut *ptr }))
}

pub fn set_active_window(h: WindowHandle) {
    ACTIVE_WINDOW.with(|c| c.set(h));
}

pub fn current_window_handle() -> WindowHandle {
    ACTIVE_WINDOW.with(|c| c.get())
}
