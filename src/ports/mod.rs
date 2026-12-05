// The Qt5 FFI bindings and the thread-local active view/tree are the crate's
// unsafe boundary. Everywhere else is checked with `unsafe_code = "deny"`.
#![allow(unsafe_code)]

use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate};
use crate::types::{WindowHandle, QueryKind};
use crate::menu::MenuItem;
use crate::shortcut::Shortcut;
use std::path::PathBuf;
use std::cell::Cell;

pub mod active;
pub mod dummy;
#[cfg(all(target_os = "linux", widgetlab_qt5))]
pub mod qt5;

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
    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize>;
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
    let ptr = ACTIVE_SERVICES.with(|c| c.get());
    let ptr = ptr.expect("no active backend");
    f(unsafe { &mut *ptr })
}

pub fn set_active_window(h: WindowHandle) {
    ACTIVE_WINDOW.with(|c| c.set(h));
}

pub fn current_window_handle() -> WindowHandle {
    ACTIVE_WINDOW.with(|c| c.get())
}
