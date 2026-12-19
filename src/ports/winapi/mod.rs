//! Native Win32 backend for rsfusion.
//!
//! The shape follows the Qt5 and AppKit ports: every widget has a native child
//! window, all of them are siblings under a flat content host (window-absolute
//! rectangles are what the layout engine produces), and `InboundUpdate`s drive
//! creation, property changes and destruction. Native notifications come back
//! through the shared `wndproc` and fire `Event`s into the installed handler.
//!
//! Flicker is handled deliberately: top-level windows use `WS_EX_COMPOSITED`,
//! `WM_ERASEBKGND` is swallowed, custom controls paint into a memory DC, and
//! geometry changes are applied in one `DeferWindowPos` batch. That is also why
//! `push_updates` owns the batching rather than each widget applying itself.

mod dialogs;
mod icons;
mod support;
mod widgets;
mod window;

// Every binary linking rsfusion gets the Common Controls 6.0 resource. The
// build script puts `rsfusion.manifest` and this marker symbol in one object
// archived as `librsfusion_manifest.a`; calling the marker below makes the
// linker pull that object into the final executable, resource section included.
#[cfg(target_env = "gnu")]
extern "C" {
    fn rsfusion_manifest_marker();
}

#[cfg(target_env = "gnu")]
fn keep_manifest() {
    unsafe { rsfusion_manifest_marker() }
}

use crate::menu::MenuItem;
use crate::ports::{Backend, MsgBoxKind, Services};
use crate::tree::{EltId, Event, EventKind, InboundUpdate, OutboundUpdate, WidgetKind};
use crate::types::*;

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) const CLASS_NAME: &str = "RsfusionWindow";

/// `WM_APP + n` messages owned by the port.
const WM_WAKE: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_TICK: u32 = WM_APP + 3;

/// Timer used by the snapshot harness.
pub(super) const TIMER_SNAPSHOT: usize = 1;

/// The cross-thread half of `wake()`.
pub(super) struct WakeState {
    window: Mutex<Option<usize>>,
    pending: AtomicBool,
}

impl WakeState {
    fn new() -> Self {
        Self {
            window: Mutex::new(None),
            pending: AtomicBool::new(false),
        }
    }
}

thread_local! {
    /// The backend a native message should be dispatched to. Set as soon as the
    /// backend is in its final location (which is `push_updates`, after `run`
    /// has taken ownership), and cleared on drop.
    static BACKEND: Cell<usize> = const { Cell::new(0) };
}

pub(super) fn set_backend_ptr(b: *mut Win32Backend) {
    BACKEND.with(|c| c.set(b as usize));
}

pub(super) fn clear_backend_ptr() {
    BACKEND.with(|c| c.set(0));
}

pub(super) fn backend_mut() -> Option<&'static mut Win32Backend> {
    let p = BACKEND.with(|c| c.get());
    if p == 0 {
        None
    } else {
        Some(unsafe { &mut *(p as *mut Win32Backend) })
    }
}

/// `SendMessageW` in the `windows` crate takes optional message words. Every
/// call inside the port has real ones, so this keeps the call sites readable.
pub(crate) fn sm(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { SendMessageW(hwnd, msg, Some(wparam), Some(lparam)) }
}

/// What an HWND of ours is. Registered immediately after creation; messages
/// that arrive during `WM_CREATE` simply fall through to `DefWindowProc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Main,
    Host,
    Dialog,
    Wake,
    SelfDrawn,
    Table,
    Tree,
    Splitter,
    Image,
    Spin,
    DoubleSpin,
    ProgressDialog,
    ToolBar,
    Progress,
}

/// One open window: the top-level HWND, the content host (main window only),
/// and the element that reports its resizes/lifecycle.
pub(super) struct WindowEntry {
    pub top: HWND,
    pub host: HWND,
    pub node: Option<EltId>,
    pub on_screen: bool,
    /// Minimum client size in logical pixels.
    pub min: (i32, i32),
}

struct ModalState {
    top: HWND,
    accepted: bool,
    done: bool,
}

/// A spin box is a composite: an edit control and an up-down control inside a
/// plain window. The container is what layout moves.
pub(super) struct SpinParts {
    pub edit: HWND,
    pub updown: HWND,
}

pub struct Win32Backend {
    pub(super) hinstance: HINSTANCE,
    pub(super) main: HWND,
    pub(super) host: HWND,
    pub(super) wake_hwnd: HWND,
    pub(super) roles: HashMap<usize, Role>,
    pub(super) widgets: HashMap<EltId, HWND>,
    pub(super) kinds: HashMap<EltId, WidgetKind>,
    pub(super) hwnd_ids: HashMap<usize, EltId>,
    pub(super) window_stack: Vec<WindowEntry>,
    pub(super) texts: HashMap<EltId, String>,
    pub(super) options: HashMap<EltId, Vec<String>>,
    pub(super) ranges: HashMap<EltId, (i64, i64)>,
    pub(super) page_steps: HashMap<EltId, i64>,
    pub(super) decimals: HashMap<EltId, i32>,
    pub(super) orientations: HashMap<EltId, bool>,
    pub(super) tab_selected: HashMap<EltId, i32>,
    pub(super) colors: HashMap<EltId, (Color, Color)>,
    pub(super) selections: HashMap<EltId, Vec<usize>>,
    pub(super) sel_ranges: HashMap<EltId, SelRange>,
    pub(super) icons: HashMap<EltId, HICON>,
    pub(super) image_dibs: HashMap<EltId, HBITMAP>,
    pub(super) image_sizes: HashMap<EltId, (i32, i32)>,
    pub(super) window_icons: Vec<HICON>,
    pub(super) menu_bitmaps: Vec<HBITMAP>,
    pub(super) main_menu: Option<HMENU>,
    pub(super) canvases: HashMap<EltId, (i32, i32, Vec<crate::canvas::DrawCommand>)>,
    pub(super) spin_parts: HashMap<EltId, SpinParts>,
    pub(super) progress_values: HashMap<EltId, i64>,
    pub(super) progress_text: HashMap<EltId, bool>,
    pub(super) geometry: HashMap<EltId, Rect>,
    pub(super) pending_moves: Vec<(HWND, RECT)>,
    pub(super) main_client: (i32, i32),
    pub(super) event_handler: Option<Box<dyn FnMut(&mut Win32Backend, EltId, Event)>>,
    pub(super) pending_outbound: Vec<OutboundUpdate>,
    pub(super) suppress_echo: bool,
    /// An explicit `focus` request waiting for its window to be shown.
    pub(super) pending_focus: Option<EltId>,
    pub(super) wake_state: Arc<WakeState>,
    pub(super) root_id: Option<EltId>,
    pub(super) quitting: bool,
    modals: Vec<ModalState>,
    pub(super) menu_actions: HashMap<u32, String>,
    pub(super) shortcut_actions: HashMap<u32, String>,
    /// Widget-scoped shortcuts keyed by target node.
    pub(super) widget_shortcuts: HashMap<EltId, Vec<crate::shortcut::Shortcut>>,
    pub(super) next_command_id: u32,
    pub(super) haccel: Option<HACCEL>,
    pub(super) toolbar: Option<HWND>,
    pub(super) toolbar_height: i32,
    pub(super) toolbar_width: i32,
    pub(super) tray: Option<dialogs::tray::TrayState>,
    pub(super) fonts: HashMap<u32, HFONT>,
    pub(super) brushes: HashMap<u32, HBRUSH>,
    pub(super) snapshot_path: Option<PathBuf>,
    /// Restored after a programmatic text write; `EN_CHANGE` is delivered
    /// synchronously from inside `SetWindowTextW`.
    echo_depth: u32,
}

impl Win32Backend {
    pub fn new() -> Self {
        keep_manifest();
        unsafe { Self::new_inner() }
    }

    unsafe fn new_inner() -> Self {
        let hinstance = HINSTANCE(GetModuleHandleW(None).expect("GetModuleHandleW failed").0);

        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_WIN95_CLASSES
                | ICC_DATE_CLASSES
                | ICC_USEREX_CLASSES
                | ICC_STANDARD_CLASSES
                | ICC_BAR_CLASSES
                | ICC_TAB_CLASSES
                | ICC_LISTVIEW_CLASSES
                | ICC_TREEVIEW_CLASSES
                | ICC_PROGRESS_CLASS
                | ICC_UPDOWN_CLASS
                | ICC_INTERNET_CLASSES
                | ICC_PAGESCROLLER_CLASS
                | ICC_COOL_CLASSES,
        };
        let _ = InitCommonControlsEx(&icc);

        window::register_class(hinstance);

        let class = window::class_ptr();
        let title = support::wide("Rsfusion");
        let main_ex = if std::env::var_os("RSFUSION_NO_COMPOSITED").is_some() {
            WS_EX_CONTROLPARENT
        } else {
            WS_EX_COMPOSITED | WS_EX_CONTROLPARENT
        };
        let main = CreateWindowExW(
            main_ex,
            class,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            420,
            320,
            None,
            None,
            Some(hinstance),
            None,
        )
        .expect("CreateWindowExW(main) failed");

        let host = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(main),
            None,
            Some(hinstance),
            None,
        )
        .expect("CreateWindowExW(host) failed");

        let wake_hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )
        .expect("CreateWindowExW(wake) failed");

        let mut backend = Self {
            hinstance,
            main,
            host,
            wake_hwnd,
            roles: HashMap::new(),
            widgets: HashMap::new(),
            kinds: HashMap::new(),
            hwnd_ids: HashMap::new(),
            window_stack: Vec::new(),
            texts: HashMap::new(),
            options: HashMap::new(),
            ranges: HashMap::new(),
            page_steps: HashMap::new(),
            decimals: HashMap::new(),
            orientations: HashMap::new(),
            tab_selected: HashMap::new(),
            colors: HashMap::new(),
            selections: HashMap::new(),
            sel_ranges: HashMap::new(),
            icons: HashMap::new(),
            image_dibs: HashMap::new(),
            image_sizes: HashMap::new(),
            window_icons: Vec::new(),
            menu_bitmaps: Vec::new(),
            main_menu: None,
            canvases: HashMap::new(),
            spin_parts: HashMap::new(),
            progress_values: HashMap::new(),
            progress_text: HashMap::new(),
            geometry: HashMap::new(),
            pending_moves: Vec::new(),
            main_client: (420, 320),
            event_handler: None,
            pending_outbound: Vec::new(),
            suppress_echo: false,
            pending_focus: None,
            wake_state: Arc::new(WakeState::new()),
            root_id: None,
            quitting: false,
            modals: Vec::new(),
            menu_actions: HashMap::new(),
            shortcut_actions: HashMap::new(),
            widget_shortcuts: HashMap::new(),
            next_command_id: 1000,
            haccel: None,
            toolbar: None,
            toolbar_height: 0,
            toolbar_width: 0,
            tray: None,
            fonts: HashMap::new(),
            brushes: HashMap::new(),
            snapshot_path: crate::ports::winapi::window::snapshot_argument(),
            echo_depth: 0,
        };

        backend.roles.insert(main.0 as usize, Role::Main);
        backend.roles.insert(host.0 as usize, Role::Host);
        backend.roles.insert(wake_hwnd.0 as usize, Role::Wake);
        backend.window_stack.push(WindowEntry {
            top: main,
            host,
            node: None,
            on_screen: false,
            min: (0, 0),
        });
        *backend
            .wake_state
            .window
            .lock()
            .expect("win32 wake mutex poisoned") = Some(wake_hwnd.0 as usize);
        support::set_current_scale(support::scale_of(main));
        backend
    }

    pub(super) fn install_self(&mut self) {
        set_backend_ptr(self);
    }

    pub fn fire_event(&mut self, id: EltId, event: Event) {
        support::set_current_scale(support::scale_of(self.current_top()));
        let Some(handler) = self.event_handler.as_mut() else {
            return;
        };
        let handler: *mut Box<dyn FnMut(&mut Win32Backend, EltId, Event)> = handler;
        unsafe { (*handler)(self, id, event) };
    }

    pub(super) fn scale(&self) -> f32 {
        match self.window_stack.last() {
            Some(entry) => support::scale_of(entry.top),
            None => 1.0,
        }
    }

    pub(super) fn current_top(&self) -> HWND {
        self.window_stack.last().map(|e| e.top).unwrap_or(self.main)
    }

    pub(super) fn native_parent(&self) -> HWND {
        match self.window_stack.last() {
            Some(entry) if !entry.host.0.is_null() => entry.host,
            Some(entry) => entry.top,
            None => self.host,
        }
    }

    /// Focus the control named by the latest pending `focus` request when its
    /// native HWND exists. Returns whether a request was applied.
    pub(super) fn apply_pending_focus(&mut self) -> bool {
        let Some(id) = self.pending_focus.take() else {
            return false;
        };
        if let Some(&hwnd) = self.widgets.get(&id) {
            if !hwnd.0.is_null() {
                unsafe {
                    let _ = SetFocus(Some(hwnd));
                }
                return true;
            }
        }
        false
    }

    pub(super) fn font_for(&mut self, hwnd: HWND) -> HFONT {
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let dpi = if dpi == 0 { 96 } else { dpi };
        if let Some(&font) = self.fonts.get(&dpi) {
            return font;
        }
        let mut ncm = NONCLIENTMETRICSW {
            cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        unsafe {
            let _ = SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                ncm.cbSize,
                Some(&mut ncm as *mut _ as *mut core::ffi::c_void),
                0,
                dpi,
            );
        }
        let font = unsafe { CreateFontIndirectW(&ncm.lfMessageFont) };
        self.fonts.insert(dpi, font);
        font
    }

    pub(super) fn apply_control_font(&mut self, hwnd: HWND) {
        let font = self.font_for(hwnd);
        sm(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
    }

    pub(super) fn brush_for(&mut self, color: Color) -> HBRUSH {
        let Some(c) = support::colorref(color) else {
            return unsafe { GetSysColorBrush(COLOR_WINDOW) };
        };
        if let Some(&b) = self.brushes.get(&c.0) {
            return b;
        }
        let brush = unsafe { CreateSolidBrush(c) };
        self.brushes.insert(c.0, brush);
        brush
    }

    pub(super) fn set_text_silent(&mut self, hwnd: HWND, text: &str) {
        self.echo_depth += 1;
        let w = support::wide(text);
        unsafe {
            let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
        }
        self.echo_depth -= 1;
    }

    pub(super) fn get_text(&self, hwnd: HWND) -> String {
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let got = unsafe { GetWindowTextW(hwnd, &mut buf) };
        unsafe { support::string_from_utf16(buf.as_ptr(), got.max(0) as usize) }
    }

    pub(super) fn user_echo(&self) -> bool {
        self.suppress_echo || self.echo_depth > 0
    }

    pub(super) fn record_geometry(&mut self, id: EltId, hwnd: HWND, rect: Rect) {
        self.geometry.insert(id, rect);
        let scale = self.scale();
        let mut r = support::rect_to_native(rect, scale);
        if self.kinds.get(&id) == Some(&WidgetKind::Text) {
            widgets::text::sync_centerimage(hwnd, Some(r.right - r.left));
        }
        if self.kinds.get(&id) == Some(&WidgetKind::ComboBox) {
            // A Win32 combo box keeps its closed height from the font and item
            // metrics; the height passed to SetWindowPos only sizes the drop
            // list. The layout gives it a slot like every other widget, so
            // move the shorter native control to the middle of that slot.
            let mut current = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut current) }.is_ok() {
                let native = current.bottom - current.top;
                let slot = r.bottom - r.top;
                if native > 0 && slot > native {
                    r.top += (slot - native) / 2;
                }
            }
        }
        self.pending_moves.push((hwnd, r));
    }

    fn flush_geometry(&mut self) {
        if self.pending_moves.is_empty() {
            return;
        }
        let moves = std::mem::take(&mut self.pending_moves);
        unsafe {
            if let Ok(mut hdwp) = BeginDeferWindowPos(moves.len() as i32) {
                for (hwnd, r) in &moves {
                    if hwnd.0.is_null() || !IsWindow(Some(*hwnd)).as_bool() {
                        continue;
                    }
                    let w = (r.right - r.left).max(0);
                    let h = (r.bottom - r.top).max(0);
                    match DeferWindowPos(
                        hdwp,
                        *hwnd,
                        None,
                        r.left,
                        r.top,
                        w,
                        h,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_NOREDRAW,
                    ) {
                        Ok(next) => hdwp = next,
                        Err(_) => break,
                    }
                }
                let _ = EndDeferWindowPos(hdwp);
            }
            widgets::splitter::lower_all(self);
            self.invalidate_content();
        }
    }

    pub(super) fn invalidate_content(&self) {
        let hwnd = self
            .window_stack
            .last()
            .map(|e| if e.host.0.is_null() { e.top } else { e.host })
            .unwrap_or(self.host);
        unsafe {
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
    }

    pub(super) fn apply_geometry(&mut self, id: EltId, rect: Rect) {
        let Some(kind) = self.kinds.get(&id).copied() else {
            return;
        };
        if kind == WidgetKind::Window {
            let Some(entry) = self.window_stack.last_mut() else {
                return;
            };
            if entry.host.0.is_null() {
                // A dialog: resize its client area. The window is not visible
                // yet in the normal path, so this is the size it opens at.
                let scale = support::scale_of(entry.top);
                let style = unsafe { WINDOW_STYLE(GetWindowLongW(entry.top, GWL_STYLE) as u32) };
                let ex = unsafe { WINDOW_EX_STYLE(GetWindowLongW(entry.top, GWL_EXSTYLE) as u32) };
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: support::logical_to_physical(rect.width, scale),
                    bottom: support::logical_to_physical(rect.height, scale),
                };
                unsafe {
                    let _ =
                        AdjustWindowRectExForDpi(&mut r, style, false, ex, (scale * 96.0) as u32);
                    let _ = SetWindowPos(
                        entry.top,
                        None,
                        0,
                        0,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            } else {
                self.main_client = (rect.width.max(0), rect.height.max(0));
            }
            self.geometry.insert(id, rect);
            return;
        }
        if widgets::splitter::is_pane(id) {
            self.geometry.insert(id, rect);
            widgets::splitter::layout_child(self, id, rect);
            return;
        }
        let Some(&hwnd) = self.widgets.get(&id) else {
            return;
        };
        self.record_geometry(id, hwnd, rect);
    }

    pub(super) fn apply_minimum_size(&mut self, id: EltId, rect: Rect) {
        if self.kinds.get(&id) != Some(&WidgetKind::Window) {
            return;
        }
        let has_menu = self.main_menu.is_some();
        let Some(entry) = self.window_stack.last_mut() else {
            return;
        };
        entry.min = (rect.width, rect.height);
        // Qt grows a window when its minimum exceeds the current size; Win32's
        // WM_GETMINMAXINFO only stops the user shrinking it. Do both.
        if entry.on_screen {
            let scale = support::scale_of(entry.top);
            let mut client = RECT::default();
            unsafe {
                let _ = GetClientRect(entry.top, &mut client);
            }
            let want_w = support::logical_to_physical(rect.width.max(self.toolbar_width), scale);
            let want_h = support::logical_to_physical(rect.height + self.toolbar_height, scale);
            if client.right - client.left < want_w || client.bottom - client.top < want_h {
                let style = unsafe { WINDOW_STYLE(GetWindowLongW(entry.top, GWL_STYLE) as u32) };
                let ex = unsafe { WINDOW_EX_STYLE(GetWindowLongW(entry.top, GWL_EXSTYLE) as u32) };
                let mut r = RECT {
                    left: 0,
                    top: 0,
                    right: want_w,
                    bottom: want_h,
                };
                unsafe {
                    let _ = AdjustWindowRectExForDpi(
                        &mut r,
                        style,
                        has_menu && !entry.host.0.is_null(),
                        ex,
                        (scale * 96.0) as u32,
                    );
                    let _ = SetWindowPos(
                        entry.top,
                        None,
                        0,
                        0,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    pub(super) fn create_widget(&mut self, id: EltId, parent: Option<EltId>, kind: WidgetKind) {
        if kind == WidgetKind::Window {
            window::create(self, id);
            return;
        }
        if matches!(kind, WidgetKind::Container | WidgetKind::Spacer) {
            self.kinds.insert(id, kind);
            if let Some(parent) = parent {
                if self.kinds.get(&parent) == Some(&WidgetKind::Splitter) {
                    widgets::splitter::add_child(self, parent, id, HWND::default());
                }
            }
            return;
        }
        let native_parent = self.native_parent();
        let hwnd = widgets::create(self, id, native_parent, kind);
        if hwnd.0.is_null() {
            self.kinds.insert(id, kind);
            return;
        }
        self.widgets.insert(id, hwnd);
        self.kinds.insert(id, kind);
        self.hwnd_ids.insert(hwnd.0 as usize, id);
        self.apply_control_font(hwnd);
        if let Some(parent) = parent {
            if self.kinds.get(&parent) == Some(&WidgetKind::Splitter) {
                widgets::splitter::add_child(self, parent, id, hwnd);
            }
        }
    }

    pub(super) fn apply_prop(&mut self, id: EltId, kind: PropKind, value: PropValue) {
        let widget_kind = self.kinds.get(&id).copied();
        let widget = self.widgets.get(&id).copied().unwrap_or_default();

        if let Some(k) = widget_kind {
            let handled = match k {
                WidgetKind::Button => widgets::button::apply(self, id, widget, kind, &value),
                WidgetKind::CheckBox => widgets::check_box::apply(self, id, widget, kind, &value),
                WidgetKind::RadioButton => {
                    widgets::radio_button::apply(self, id, widget, kind, &value)
                }
                WidgetKind::Text => widgets::text::apply(self, id, widget, kind, &value),
                WidgetKind::Image => widgets::image::apply(self, id, widget, kind, &value),
                WidgetKind::Hyperlink => widgets::hyperlink::apply(self, id, widget, kind, &value),
                WidgetKind::TextField => widgets::text_field::apply(self, id, widget, kind, &value),
                WidgetKind::TextArea => widgets::text_area::apply(self, id, widget, kind, &value),
                WidgetKind::RichTextArea => {
                    widgets::rich_text_area::apply(self, id, widget, kind, &value)
                }
                WidgetKind::ComboBox => widgets::combo_box::apply(self, id, widget, kind, &value),
                WidgetKind::ListBox => widgets::list_box::apply(self, id, widget, kind, &value),
                WidgetKind::TabBar => widgets::tab_bar::apply(self, id, widget, kind, &value),
                WidgetKind::GroupBox => widgets::group_box::apply(self, id, widget, kind, &value),
                WidgetKind::HLine => widgets::h_line::apply(self, id, widget, kind, &value),
                WidgetKind::VLine => widgets::v_line::apply(self, id, widget, kind, &value),
                WidgetKind::Slider => widgets::slider::apply(self, id, widget, kind, &value),
                WidgetKind::SpinBox => widgets::spin_box::apply(self, id, widget, kind, &value),
                WidgetKind::DoubleSpinBox => {
                    widgets::double_spin_box::apply(self, id, widget, kind, &value)
                }
                WidgetKind::ProgressBar => {
                    widgets::progress_bar::apply(self, id, widget, kind, &value)
                }
                WidgetKind::DatePicker => {
                    widgets::date_picker::apply(self, id, widget, kind, &value)
                }
                WidgetKind::TimePicker => {
                    widgets::time_picker::apply(self, id, widget, kind, &value)
                }
                WidgetKind::ScrollBar => widgets::scroll_bar::apply(self, id, widget, kind, &value),
                WidgetKind::SelfDrawn => widgets::self_drawn::apply(self, id, widget, kind, &value),
                WidgetKind::Splitter => widgets::splitter::apply(self, id, widget, kind, &value),
                WidgetKind::Table => widgets::table::apply(self, id, widget, kind, &value),
                WidgetKind::Tree => widgets::tree::apply(self, id, widget, kind, &value),
                WidgetKind::Window => window::apply(self, id, widget, kind, &value),
                _ => false,
            };
            if handled {
                return;
            }
        }

        match (kind, value) {
            (PropKind::Focus, PropValue::Bool(focused)) => {
                if !matches!(
                    widget_kind,
                    Some(WidgetKind::Window | WidgetKind::Container | WidgetKind::Spacer)
                ) && !widget.0.is_null()
                {
                    if focused {
                        let visible = unsafe { IsWindowVisible(widget).as_bool() };
                        if visible {
                            unsafe {
                                let _ = SetFocus(Some(widget));
                            }
                        } else {
                            self.pending_focus = Some(id);
                        }
                    } else if self.pending_focus == Some(id) {
                        self.pending_focus = None;
                    }
                }
            }
            (PropKind::Text, PropValue::Text(s)) => {
                if widget_kind == Some(WidgetKind::Window) {
                    return;
                }
                if matches!(
                    widget_kind,
                    Some(WidgetKind::Container | WidgetKind::Spacer)
                ) {
                    return;
                }
                let unchanged = self.texts.get(&id) == Some(&s);
                self.texts.insert(id, s.clone());
                if unchanged
                    && matches!(
                        widget_kind,
                        Some(WidgetKind::TextField | WidgetKind::TextArea)
                    )
                {
                    return;
                }
                if !widget.0.is_null() {
                    self.set_text_silent(widget, &s);
                    // An icon-only button relies on BS_ICON to lay the image
                    // out; once there is text, drop it so both are painted.
                    if widget_kind == Some(WidgetKind::Button) {
                        let icon_only = self.icons.contains_key(&id) && s.is_empty();
                        widgets::set_style_bits(widget, BS_ICON, icon_only);
                    }
                    if widget_kind == Some(WidgetKind::Text) {
                        widgets::text::sync_centerimage(widget, None);
                    }
                }
            }
            (PropKind::Title, PropValue::Text(s)) => {
                if widget_kind == Some(WidgetKind::Window) {
                    window::set_title(self, &s);
                } else if !widget.0.is_null() {
                    self.set_text_silent(widget, &s);
                }
            }
            (PropKind::Placeholder, PropValue::Text(s)) => {
                if !widget.0.is_null() {
                    let w = support::wide(&s);
                    sm(
                        widget,
                        EM_SETCUEBANNER,
                        WPARAM(1),
                        LPARAM(w.as_ptr() as isize),
                    );
                }
            }
            (PropKind::Enabled, PropValue::Bool(b)) => {
                if !widget.0.is_null() {
                    unsafe {
                        let _ = EnableWindow(widget, b);
                    }
                }
            }
            (PropKind::Visible, PropValue::Bool(b)) => {
                if !widget.0.is_null() {
                    unsafe {
                        let _ = ShowWindow(widget, if b { SW_SHOWNA } else { SW_HIDE });
                    }
                }
            }
            (PropKind::Checked, PropValue::Bool(b)) => {
                if !widget.0.is_null() {
                    sm(
                        widget,
                        BM_SETCHECK,
                        WPARAM(if b {
                            BST_CHECKED.0 as usize
                        } else {
                            BST_UNCHECKED.0 as usize
                        }),
                        LPARAM(0),
                    );
                }
            }
            (PropKind::Geometry, PropValue::Rect(r)) => {
                self.apply_geometry(id, r);
            }
            (PropKind::MinimumSize, PropValue::Rect(r)) => {
                self.apply_minimum_size(id, r);
            }
            (PropKind::FgColor, PropValue::Color(c)) | (PropKind::BgColor, PropValue::Color(c)) => {
                let pair = self.colors.entry(id).or_default();
                if kind == PropKind::FgColor {
                    pair.0 = c;
                } else {
                    pair.1 = c;
                }
                if !widget.0.is_null() {
                    unsafe {
                        let _ = InvalidateRect(Some(widget), None, false);
                    }
                }
            }
            (PropKind::Tooltip, PropValue::Text(_)) => {
                // Tooltips are a separate native control; the widget modules
                // that carry them install one in a later pass.
            }
            (PropKind::Progress, PropValue::Int(v)) => {
                // A widget module normally handles this; the generic fallback
                // keeps a progress bar working even if it was not loaded.
                if widget_kind == Some(WidgetKind::ProgressBar) && !widget.0.is_null() {
                    self.progress_values.insert(id, v);
                    sm(widget, PBM_SETPOS, WPARAM(v.max(0) as usize), LPARAM(0));
                }
            }
            (PropKind::Min, PropValue::Int(_))
            | (PropKind::Max, PropValue::Int(_))
            | (PropKind::Value, PropValue::Int(_))
            | (PropKind::Value, PropValue::Float(_))
            | (PropKind::Options, _)
            | (PropKind::Tabs, _)
            | (PropKind::SelectedIndex, _)
            | (PropKind::Rows, _)
            | (PropKind::Selection, _)
            | (PropKind::SelRange, _)
            | (PropKind::Password, _)
            | (PropKind::Icon, _)
            | (PropKind::Flat, _)
            | (PropKind::IconSize, _)
            | (PropKind::Down, _)
            | (PropKind::LeadingIcon, _)
            | (PropKind::Align, _)
            | (PropKind::TextVisible, _)
            | (PropKind::ShowGrid, _)
            | (PropKind::WordWrap, _)
            | (PropKind::Header, _)
            | (PropKind::RowHeight, _)
            | (PropKind::NoSelection, _)
            | (PropKind::ScrollBar, _)
            | (PropKind::Default, _)
            | (PropKind::SortCol, _)
            | (PropKind::SortAsc, _)
            | (PropKind::Canvas, _)
            | (PropKind::PageStep, _)
            | (PropKind::Orientation, _)
            | (PropKind::Decimals, _)
            | (PropKind::Href, _)
            | (PropKind::Spacing, _)
            | (PropKind::Tag, _) => {}
            _ => {}
        }
    }

    pub(super) fn handle_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_ERASEBKGND => LRESULT(1),
                // Returning FALSE from WM_NCCREATE aborts creation. `WM_CREATE`
                // is the one that must return zero on success.
                WM_NCCREATE => DefWindowProcW(hwnd, msg, wparam, lparam),
                WM_CREATE => LRESULT(0),
                WM_PAINT => self.paint(hwnd),
                WM_SIZE => {
                    self.on_size(hwnd);
                    LRESULT(0)
                }
                WM_CLOSE => {
                    if self.roles.get(&(hwnd.0 as usize)) == Some(&Role::ProgressDialog) {
                        dialogs::progress::on_close(hwnd);
                    } else {
                        self.on_close(hwnd);
                    }
                    LRESULT(0)
                }
                WM_DESTROY => {
                    if hwnd == self.main {
                        PostQuitMessage(0);
                    }
                    LRESULT(0)
                }
                WM_COMMAND => {
                    if self.roles.get(&(hwnd.0 as usize)) == Some(&Role::ProgressDialog) {
                        dialogs::progress::on_command(hwnd, wparam, lparam);
                    } else if self.roles.get(&(hwnd.0 as usize)) == Some(&Role::ToolBar) {
                        dialogs::tool_bar::on_command(self, hwnd, wparam, lparam);
                    } else {
                        self.on_command(wparam, lparam);
                    }
                    LRESULT(0)
                }
                WM_NOTIFY => {
                    self.on_notify(lparam);
                    LRESULT(0)
                }
                WM_HSCROLL | WM_VSCROLL => {
                    self.on_scroll(wparam, lparam);
                    LRESULT(0)
                }
                WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
                    self.on_ctlcolor(hwnd, wparam, lparam)
                }
                WM_GETMINMAXINFO => {
                    self.on_get_min_max_info(lparam);
                    LRESULT(0)
                }
                WM_DPICHANGED => {
                    self.on_dpi_changed(hwnd, wparam, lparam);
                    LRESULT(0)
                }
                WM_WAKE | WM_TICK => {
                    if hwnd == self.wake_hwnd {
                        self.wake_state.pending.store(false, Ordering::SeqCst);
                    }
                    if let Some(root) = self.root_id {
                        self.fire_event(root, Event::Tick);
                    }
                    LRESULT(0)
                }
                WM_TRAY => {
                    dialogs::tray::on_message(self, lparam);
                    LRESULT(0)
                }
                WM_TIMER => {
                    if wparam.0 == TIMER_SNAPSHOT {
                        self.finish_snapshot();
                    }
                    LRESULT(0)
                }
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP | WM_MOUSEMOVE
                | WM_MOUSELEAVE | WM_MOUSEWHEEL | WM_SETCURSOR | WM_KEYDOWN
                | WM_SYSKEYDOWN | WM_CHAR | WM_UNICHAR | WM_GETDLGCODE | WM_SETFOCUS
                | WM_KILLFOCUS => self.on_custom_message(hwnd, msg, wparam, lparam),
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    fn on_size(&mut self, hwnd: HWND) {
        if hwnd == self.main {
            window::resize_host(self);
            if let Some(toolbar) = self.toolbar {
                let mut r = RECT::default();
                unsafe {
                    let _ = GetClientRect(self.main, &mut r);
                    let _ = SetWindowPos(
                        toolbar,
                        None,
                        0,
                        0,
                        r.right - r.left,
                        self.toolbar_height,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            return;
        }
        if self.roles.get(&(hwnd.0 as usize)) == Some(&Role::ToolBar) {
            dialogs::tool_bar::layout(self);
            return;
        }
        if hwnd == self.host || self.roles.get(&(hwnd.0 as usize)) == Some(&Role::Dialog) {
            if let Some(root) = self.root_id {
                self.fire_event(root, Event::Resized);
            }
            return;
        }
        widgets::on_size(self, hwnd);
    }

    fn on_close(&mut self, hwnd: HWND) {
        if hwnd == self.main {
            self.quit();
            return;
        }
        if self.roles.get(&(hwnd.0 as usize)) == Some(&Role::Dialog) {
            if let Some(modal) = self.modals.last_mut() {
                if modal.top == hwnd {
                    modal.accepted = false;
                    modal.done = true;
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                    return;
                }
            }
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    fn on_command(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let id = support::loword(wparam.0);
        let code = support::hiword(wparam.0);
        let child = HWND(lparam.0 as *mut core::ffi::c_void);
        if !child.0.is_null() {
            if let Some(&elt) = self.hwnd_ids.get(&(child.0 as usize)) {
                self.on_control_command(elt, child, code);
            }
            return;
        }
        if let Some(action) = self.menu_actions.get(&id).cloned() {
            if let Some(root) = self.root_id {
                self.fire_event(root, Event::MenuAction(action));
            }
        } else if let Some(action) = self.shortcut_actions.get(&id).cloned() {
            if let Some(root) = self.root_id {
                self.fire_event(root, Event::Shortcut(action));
            }
        }
    }

    fn on_control_command(&mut self, id: EltId, hwnd: HWND, code: u32) {
        let Some(kind) = self.kinds.get(&id).copied() else {
            return;
        };
        match kind {
            WidgetKind::Button => {
                if code == BN_CLICKED && !self.user_echo() {
                    self.fire_event(id, Event::Clicked);
                }
            }
            WidgetKind::RadioButton => {
                if code == BN_CLICKED && !self.user_echo() {
                    sm(hwnd, BM_SETCHECK, WPARAM(BST_CHECKED.0 as usize), LPARAM(0));
                    self.fire_event(id, Event::Clicked);
                }
            }
            WidgetKind::Hyperlink => {
                if code == STN_CLICKED && !self.user_echo() {
                    self.fire_event(id, Event::Clicked);
                }
            }
            WidgetKind::CheckBox => {
                if code == BN_CLICKED && !self.user_echo() {
                    let checked =
                        sm(hwnd, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == BST_CHECKED.0 as isize;
                    self.fire_event(id, Event::CheckToggled(checked));
                }
            }
            WidgetKind::TextField | WidgetKind::TextArea => {
                if code == EN_CHANGE && !self.user_echo() {
                    let text = self.get_text(hwnd);
                    self.fire_event(id, Event::TextChanged(text));
                }
            }
            WidgetKind::RichTextArea => {
                if code == EN_CHANGE && !self.user_echo() {
                    let text = self.get_text(hwnd);
                    self.fire_event(
                        id,
                        Event::TextChanged(widgets::rich_text_area::text_to_html(&text)),
                    );
                }
            }
            WidgetKind::ComboBox => {
                if code == CBN_SELCHANGE && !self.user_echo() {
                    let text = self.get_text(hwnd);
                    self.fire_event(id, Event::TextChanged(text));
                }
            }
            WidgetKind::ListBox => {
                if code == LBN_SELCHANGE && !self.user_echo() {
                    let sel = sm(hwnd, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                    if sel >= 0 {
                        self.fire_event(id, Event::SelectionChanged(vec![sel as usize]));
                    }
                }
            }
            WidgetKind::SpinBox | WidgetKind::DoubleSpinBox => {
                widgets::spin_box::on_command(self, id, hwnd, code);
            }
            _ => {}
        }
    }

    fn on_notify(&mut self, lparam: LPARAM) {
        if lparam.0 == 0 {
            return;
        }
        let nm = unsafe { &*(lparam.0 as *const NMHDR) };
        let Some(&id) = self.hwnd_ids.get(&(nm.hwndFrom.0 as usize)) else {
            return;
        };
        let Some(kind) = self.kinds.get(&id).copied() else {
            return;
        };
        match kind {
            WidgetKind::TabBar => {
                if nm.code == TCN_SELCHANGE && !self.user_echo() {
                    let sel = sm(nm.hwndFrom, TCM_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                    if sel >= 0 {
                        self.fire_event(id, Event::TabChanged(sel as usize));
                    }
                }
            }
            WidgetKind::DatePicker | WidgetKind::TimePicker => {
                if nm.code == DTN_DATETIMECHANGE && !self.user_echo() {
                    let text = self.get_text(nm.hwndFrom);
                    self.fire_event(id, Event::TextChanged(text));
                }
            }
            WidgetKind::SpinBox | WidgetKind::DoubleSpinBox => {
                widgets::spin_box::on_notify(self, id, nm.hwndFrom, nm.code);
            }
            WidgetKind::Table => widgets::table::on_notify(self, id, nm.hwndFrom, nm.code),
            WidgetKind::Tree => widgets::tree::on_notify(self, id, nm.hwndFrom, nm.code),
            _ => {}
        }
    }

    fn on_scroll(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let hwnd = HWND(lparam.0 as *mut core::ffi::c_void);
        let Some(&id) = self.hwnd_ids.get(&(hwnd.0 as usize)) else {
            return;
        };
        let Some(kind) = self.kinds.get(&id).copied() else {
            return;
        };
        if self.user_echo() {
            return;
        }
        match kind {
            WidgetKind::Slider => {
                let v = sm(hwnd, widgets::TBM_GETPOS, WPARAM(0), LPARAM(0)).0;
                self.fire_event(id, Event::ValueChanged(v as i64));
            }
            WidgetKind::ScrollBar => {
                let mut si = SCROLLINFO {
                    cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_ALL,
                    ..Default::default()
                };
                let v = unsafe {
                    if GetScrollInfo(hwnd, SB_CTL, &mut si).is_ok() {
                        match support::loword(wparam.0) as u32 {
                            x if x == SB_THUMBTRACK.0 as u32 || x == SB_THUMBPOSITION.0 as u32 => {
                                si.nTrackPos as i64
                            }
                            _ => si.nPos as i64,
                        }
                    } else {
                        0
                    }
                };
                self.fire_event(id, Event::ValueChanged(v));
            }
            _ => {}
        }
    }

    fn on_ctlcolor(&mut self, _parent: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let child = HWND(lparam.0 as *mut core::ffi::c_void);
        let Some(&id) = self.hwnd_ids.get(&(child.0 as usize)) else {
            return unsafe { DefWindowProcW(_parent, WM_CTLCOLORSTATIC, wparam, lparam) };
        };
        let (fg, bg) = self.colors.get(&id).copied().unwrap_or_default();
        let hdc = HDC(wparam.0 as *mut core::ffi::c_void);
        unsafe {
            if let Some(c) = support::colorref(fg) {
                SetTextColor(hdc, c);
            }
            let brush = match support::colorref(bg) {
                Some(c) => {
                    SetBkColor(hdc, c);
                    HGDIOBJ(self.brush_for(bg).0)
                }
                None => {
                    SetBkMode(hdc, TRANSPARENT);
                    HGDIOBJ(GetSysColorBrush(COLOR_WINDOW).0)
                }
            };
            LRESULT(brush.0 as isize)
        }
    }

    fn on_get_min_max_info(&mut self, lparam: LPARAM) {
        if lparam.0 == 0 || self.modals.last().is_some() {
            return;
        }
        let mmi = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
        let Some(entry) = self.window_stack.last() else {
            return;
        };
        if entry.host.0.is_null() {
            return;
        }
        let scale = support::scale_of(entry.top);
        let style = unsafe { WINDOW_STYLE(GetWindowLongW(entry.top, GWL_STYLE) as u32) };
        let ex = unsafe { WINDOW_EX_STYLE(GetWindowLongW(entry.top, GWL_EXSTYLE) as u32) };
        let mut r = RECT {
            left: 0,
            top: 0,
            right: support::logical_to_physical(entry.min.0.max(self.toolbar_width), scale),
            bottom: support::logical_to_physical(entry.min.1 + self.toolbar_height, scale),
        };
        unsafe {
            let _ = AdjustWindowRectExForDpi(
                &mut r,
                style,
                self.main_menu.is_some(),
                ex,
                (scale * 96.0) as u32,
            );
        }
        mmi.ptMinTrackSize.x = r.right - r.left;
        mmi.ptMinTrackSize.y = r.bottom - r.top;
    }

    fn on_dpi_changed(&mut self, hwnd: HWND, _wparam: WPARAM, lparam: LPARAM) {
        if lparam.0 == 0 {
            return;
        }
        let r = unsafe { &*(lparam.0 as *const RECT) };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.fonts.clear();
        support::set_current_scale(support::scale_of(hwnd));
        if let Some(root) = self.root_id {
            self.fire_event(root, Event::Resized);
        }
    }

    fn on_custom_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let Some(role) = self.roles.get(&(hwnd.0 as usize)).copied() else {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        };
        match role {
            Role::SelfDrawn => widgets::self_drawn::on_message(self, hwnd, msg, wparam, lparam),
            Role::Splitter => widgets::splitter::on_message(self, hwnd, msg, wparam, lparam),
            Role::Table => widgets::table::on_message(self, hwnd, msg, wparam, lparam),
            Role::Tree => widgets::tree::on_message(self, hwnd, msg, wparam, lparam),
            Role::Image => widgets::image::on_message(self, hwnd, msg, wparam, lparam),
            Role::Spin | Role::DoubleSpin => {
                widgets::spin_box::on_message(self, hwnd, msg, wparam, lparam)
            }
            Role::Progress => widgets::progress_bar::on_message(self, hwnd, msg, wparam, lparam),
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn paint(&mut self, hwnd: HWND) -> LRESULT {
        let role = self.roles.get(&(hwnd.0 as usize)).copied();
        match role {
            Some(Role::SelfDrawn) => widgets::self_drawn::paint(self, hwnd),
            Some(Role::Splitter) => widgets::splitter::paint(self, hwnd),
            Some(Role::Table) => widgets::table::paint(self, hwnd),
            Some(Role::Tree) => widgets::tree::paint(self, hwnd),
            Some(Role::Image) => widgets::image::paint(self, hwnd),
            Some(Role::Spin | Role::DoubleSpin) => widgets::spin_box::paint(self, hwnd),
            Some(Role::ToolBar) => dialogs::tool_bar::paint(self, hwnd),
            Some(Role::Progress) => widgets::progress_bar::paint(self, hwnd),
            Some(Role::Main | Role::Host | Role::Dialog) => paint_background(self, hwnd),
            // An unregistered window of our class (the modal input prompts) is
            // still a paint surface. Leaving WM_PAINT unvalidated here makes
            // Windows repost it forever and starve timers and input.
            _ => paint_background(self, hwnd),
        }
    }

    pub(super) fn begin_paint(&self, hwnd: HWND) -> (HDC, PAINTSTRUCT, HDC, HBITMAP, HGDIOBJ) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let w = (r.right - r.left).max(1);
            let h = (r.bottom - r.top).max(1);
            let mem = CreateCompatibleDC(Some(hdc));
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            (hdc, ps, mem, bmp, old)
        }
    }

    pub(super) fn end_paint(
        &self,
        hwnd: HWND,
        hdc: HDC,
        ps: &PAINTSTRUCT,
        mem: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
    ) {
        unsafe {
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let _ = BitBlt(
                hdc,
                0,
                0,
                r.right - r.left,
                r.bottom - r.top,
                Some(mem),
                0,
                0,
                SRCCOPY,
            );
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem);
            let _ = EndPaint(hwnd, ps);
        }
    }

    fn finish_snapshot(&mut self) {
        let Some(path) = self.snapshot_path.clone() else {
            return;
        };
        unsafe { window::write_snapshot(self, &path) };
        self.quit();
    }
}

fn paint_background(_backend: &Win32Backend, hwnd: HWND) -> LRESULT {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let brush = GetSysColorBrush(COLOR_WINDOW);
        FillRect(hdc, &r, brush);
        let _ = EndPaint(hwnd, &ps);
    }
    LRESULT(0)
}

impl Default for Win32Backend {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Win32Backend {
    fn drop(&mut self) {
        *self
            .wake_state
            .window
            .lock()
            .expect("win32 wake mutex poisoned") = None;
        unsafe {
            for (_, icon) in self.icons.drain() {
                icons::destroy_icon(icon);
            }
            for (_, dib) in self.image_dibs.drain() {
                icons::destroy_bitmap(dib);
            }
            for icon in self.window_icons.drain(..) {
                icons::destroy_icon(icon);
            }
            for bitmap in self.menu_bitmaps.drain(..) {
                icons::destroy_bitmap(bitmap);
            }
            if let Some(menu) = self.main_menu.take() {
                let _ = DestroyMenu(menu);
            }
            dialogs::progress::close_all();
            if let Some(tray) = self.tray.take() {
                dialogs::tray::remove(&tray);
            }
            for (_, font) in self.fonts.drain() {
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
            for (_, brush) in self.brushes.drain() {
                let _ = DeleteObject(HGDIOBJ(brush.0));
            }
            if let Some(accel) = self.haccel.take() {
                let _ = DestroyAcceleratorTable(accel);
            }
            if !self.main.0.is_null() {
                let _ = DestroyWindow(self.main);
            }
            if !self.wake_hwnd.0.is_null() {
                let _ = DestroyWindow(self.wake_hwnd);
            }
        }
        clear_backend_ptr();
    }
}

fn current_platform_theme() -> crate::theme::Theme {
    let sys = |index: SYS_COLOR_INDEX| -> Color {
        let value = COLORREF(unsafe { GetSysColor(index) });
        support::color_from_ref(value)
    };
    let background = sys(COLOR_BTNFACE);
    let dark = crate::theme::is_dark_color(background);
    let mut theme = if dark {
        crate::theme::Theme::dark()
    } else {
        crate::theme::Theme::light()
    };
    theme.palette.background = background;
    theme.palette.surface = sys(COLOR_WINDOW);
    theme.palette.foreground = sys(COLOR_WINDOWTEXT);
    theme.palette.border = sys(COLOR_3DSHADOW);
    let muted = sys(COLOR_GRAYTEXT);
    theme.palette.muted_foreground = if muted != background {
        muted
    } else {
        crate::theme::blend(theme.palette.foreground, background, 0.45)
    };
    let highlight = sys(COLOR_HIGHLIGHT);
    theme.palette.selection = highlight;
    theme.palette.accent = highlight;
    let link = sys(COLOR_HOTLIGHT);
    if link != background {
        theme.palette.link = link;
    }

    let mut ncm = NONCLIENTMETRICSW {
        cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            ncm.cbSize,
            Some(&mut ncm as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if ok {
        let len = ncm
            .lfMessageFont
            .lfFaceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(ncm.lfMessageFont.lfFaceName.len());
        let family = String::from_utf16_lossy(&ncm.lfMessageFont.lfFaceName[..len]);
        if !family.is_empty() {
            theme.ui_font.family = family;
        }
        let raw_height = ncm.lfMessageFont.lfHeight;
        let physical_height = if raw_height < 0 { -raw_height } else { raw_height };
        if physical_height > 0 {
            let size = support::physical_to_logical(physical_height, support::screen_scale()).max(1);
            theme.ui_font.size = size;
            theme.monospace_font.size = size;
        }
    }
    theme.monospace_font.family = "monospace".to_string();
    theme.dark = dark;
    theme
}

fn measure_text_with_scale(
    font: &crate::canvas::FontSpec,
    text: &str,
    scale: f32,
) -> (i32, i32) {
    let dc = support::screen_dc();
    let hfont = widgets::self_drawn::canvas_font(font, scale);
    let mut size = SIZE::default();
    let mut tm = TEXTMETRICW::default();
    let wide = support::wide(text);
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(hfont.0));
        let _ = GetTextMetricsW(dc, &mut tm);
        let _ = GetTextExtentPoint32W(dc, &wide[..wide.len() - 1], &mut size);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(hfont.0));
    }
    support::release_screen_dc(dc);
    (
        support::physical_to_logical(size.cx, scale),
        support::physical_to_logical(tm.tmHeight, scale),
    )
}

fn font_metrics_with_scale(
    font: &crate::canvas::FontSpec,
    scale: f32,
) -> crate::canvas::FontMetrics {
    let dc = support::screen_dc();
    let hfont = widgets::self_drawn::canvas_font(font, scale);
    let mut tm = TEXTMETRICW::default();
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(hfont.0));
        let ok = GetTextMetricsW(dc, &mut tm).as_bool();
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(hfont.0));
        if ok {
            support::release_screen_dc(dc);
            let ascent = support::physical_to_logical(tm.tmAscent, scale);
            let descent = support::physical_to_logical(tm.tmDescent, scale);
            let height = support::physical_to_logical(tm.tmHeight, scale);
            return crate::canvas::FontMetrics {
                height: height.max(ascent + descent),
                ascent,
                descent,
            };
        }
    }
    support::release_screen_dc(dc);
    crate::canvas::FontMetrics::fallback(font)
}

fn win32_measure_text(font: &crate::canvas::FontSpec, text: &str) -> (i32, i32) {
    measure_text_with_scale(font, text, support::current_scale())
}

fn win32_font_metrics(font: &crate::canvas::FontSpec) -> crate::canvas::FontMetrics {
    font_metrics_with_scale(font, support::current_scale())
}

impl Services for Win32Backend {
    fn push_updates(&mut self, updates: Vec<InboundUpdate>) {
        self.install_self();
        for u in updates {
            match u {
                InboundUpdate::Create { id, parent, kind } => {
                    if self.root_id.is_none() {
                        self.root_id = Some(id);
                    }
                    self.create_widget(id, parent, kind);
                }
                InboundUpdate::Destroy { id } => self.destroy_widget(id),
                InboundUpdate::SetProp {
                    id,
                    prop: (kind, value),
                } => self.apply_prop(id, kind, value),
                InboundUpdate::SetCell {
                    table,
                    child,
                    row,
                    column,
                } => widgets::set_cell(self, table, child, row, column),
                InboundUpdate::SetShortcuts { id, shortcuts } => {
                    if shortcuts.is_empty() {
                        self.widget_shortcuts.remove(&id);
                    } else {
                        self.widget_shortcuts.insert(id, shortcuts);
                    }
                }
            }
        }
        self.flush_geometry();
    }

    fn pull_updates(&mut self) -> Vec<OutboundUpdate> {
        std::mem::take(&mut self.pending_outbound)
    }

    fn process_events(&mut self) {
        self.install_self();
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    self.quitting = true;
                    break;
                }
                if widgets::handle_shortcut_message(self, &msg) {
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn query(&self, id: EltId, what: QueryKind) -> (i32, i32) {
        let kind = self.kinds.get(&id).copied();
        let hwnd = self.widgets.get(&id).copied().unwrap_or_default();
        if !hwnd.0.is_null() {
            if let Some(size) = widgets::query(self, id, hwnd, what) {
                return size;
            }
        }
        let text = self.texts.get(&id).cloned().unwrap_or_default();
        let scale = self.scale();
        let (w, h) = unsafe { widgets::fallback_hint(self, hwnd, kind, &text, what) };
        (
            support::physical_to_logical(w, scale),
            support::physical_to_logical(h, scale),
        )
    }

    fn msgbox(&mut self, kind: MsgBoxKind, title: &str, msg: &str) {
        dialogs::msgbox::show(self, kind, title, msg);
    }

    fn confirm(&mut self, title: &str, msg: &str) -> bool {
        dialogs::msgbox::confirm(self, title, msg)
    }

    fn open_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        dialogs::file::open(self, title, filter)
    }

    fn save_file_dialog(&mut self, title: &str, filter: &str) -> Option<PathBuf> {
        dialogs::file::save(self, title, filter)
    }

    fn pick_directory_dialog(&mut self, title: &str) -> Option<PathBuf> {
        dialogs::file::pick_directory(self, title)
    }

    fn set_clipboard_text(&mut self, text: &str) {
        dialogs::clipboard::set_text(text);
    }

    fn get_clipboard_text(&mut self) -> Option<String> {
        dialogs::clipboard::get_text()
    }

    fn show_context_menu(&mut self, items: &[MenuItem]) -> Option<usize> {
        dialogs::context_menu::show(self, items)
    }

    fn color_dialog(&mut self, initial: Color) -> Option<Color> {
        dialogs::color::pick(self, initial)
    }

    fn font_dialog(&mut self, initial: Font) -> Option<Font> {
        dialogs::font::pick(self, initial)
    }

    fn input_text(
        &mut self,
        title: &str,
        label: &str,
        initial: &str,
        password: bool,
    ) -> Option<String> {
        dialogs::input::text(self, title, label, initial, password)
    }

    fn input_int(
        &mut self,
        title: &str,
        label: &str,
        initial: i64,
        min: i64,
        max: i64,
        step: i64,
    ) -> Option<i64> {
        dialogs::input::int(self, title, label, initial, min, max, step)
    }

    fn input_double(
        &mut self,
        title: &str,
        label: &str,
        initial: f64,
        min: f64,
        max: f64,
        decimals: i32,
    ) -> Option<f64> {
        dialogs::input::double(self, title, label, initial, min, max, decimals)
    }

    fn input_item(
        &mut self,
        title: &str,
        label: &str,
        items: &[String],
        current: usize,
        editable: bool,
    ) -> Option<usize> {
        dialogs::input::item(self, title, label, items, current, editable)
    }

    fn progress_dialog_open(
        &mut self,
        title: &str,
        label: &str,
        min: i64,
        max: i64,
        cancelable: bool,
    ) -> u64 {
        dialogs::progress::open(self, title, label, min, max, cancelable)
    }

    fn progress_dialog_set_value(&mut self, id: u64, value: i64, label: &str) {
        dialogs::progress::set_value(id, value, label);
    }

    fn progress_dialog_cancelled(&self, id: u64) -> bool {
        dialogs::progress::cancelled(id)
    }

    fn progress_dialog_close(&mut self, id: u64) -> bool {
        dialogs::progress::close(id)
    }

    fn window_handle(&self) -> WindowHandle {
        WindowHandle(self.main.0 as usize)
    }

    fn theme(&self) -> crate::theme::Theme {
        current_platform_theme()
    }

    fn theme_refresher(&self) -> Option<fn() -> crate::theme::Theme> {
        Some(current_platform_theme)
    }

    fn style_name(&self) -> String {
        "windows".to_string()
    }

    fn natural_button_size(
        &self,
        text: Option<&str>,
        icon: Option<&str>,
        icon_size: i32,
        flat: bool,
    ) -> (i32, i32) {
        let scale = support::screen_scale();
        let dc = support::screen_dc();
        let mut size = windows::Win32::Foundation::SIZE::default();
        let text = text.unwrap_or("");
        let wide = support::wide(text);
        unsafe {
            let old = SelectObject(dc, HGDIOBJ(GetStockObject(DEFAULT_GUI_FONT).0));
            let _ = GetTextExtentPoint32W(dc, &wide[..wide.len() - 1], &mut size);
            SelectObject(dc, old);
        }
        support::release_screen_dc(dc);
        let mut w = size.cx + 24;
        let mut h = size.cy + 12;
        if icon.is_some() {
            let s = if icon_size > 0 { icon_size } else { 16 };
            w += s + 4;
            h = h.max(s + 8);
        }
        if flat {
            w = w.max(h);
        }
        (
            support::physical_to_logical(w, scale),
            support::physical_to_logical(h, scale),
        )
    }

    fn text_metrics_resolver(&self) -> Option<crate::canvas::TextMetricsResolver> {
        Some((win32_measure_text, win32_font_metrics))
    }

    fn measure_text(
        &self,
        font: &crate::canvas::FontSpec,
        text: &str,
    ) -> (i32, i32) {
        let scale = support::scale_of(self.current_top());
        measure_text_with_scale(font, text, scale)
    }

    fn font_metrics(
        &self,
        font: &crate::canvas::FontSpec,
    ) -> crate::canvas::FontMetrics {
        let scale = support::scale_of(self.current_top());
        font_metrics_with_scale(font, scale)
    }

    fn content_size(&self) -> Option<(i32, i32)> {
        let entry = self.window_stack.last()?;
        if !entry.on_screen {
            return None;
        }
        let target = if entry.host.0.is_null() {
            entry.top
        } else {
            entry.host
        };
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(target, &mut r);
        }
        let scale = support::scale_of(entry.top);
        let w = support::physical_to_logical(r.right - r.left, scale);
        let h = support::physical_to_logical(r.bottom - r.top, scale);
        (w > 0 && h > 0).then_some((w, h))
    }

    fn wake(&self) {
        if self.wake_state.pending.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(window) = *self
            .wake_state
            .window
            .lock()
            .expect("win32 wake mutex poisoned")
        {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(window as *mut core::ffi::c_void)),
                    WM_WAKE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    fn waker(&self) -> crate::mpsc::Waker {
        let state = Arc::clone(&self.wake_state);
        crate::mpsc::Waker::new(move || {
            if state.pending.swap(true, Ordering::SeqCst) {
                return;
            }
            if let Some(window) = *state.window.lock().expect("win32 wake mutex poisoned") {
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(window as *mut core::ffi::c_void)),
                        WM_WAKE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        })
    }

    fn exec_modal(&mut self, id: EltId) -> bool {
        let Some(&hwnd) = self.widgets.get(&id) else {
            return false;
        };
        if let Some(entry) = self.window_stack.last_mut() {
            entry.on_screen = true;
        }
        support::set_current_scale(support::scale_of(hwnd));
        let parent = if self.window_stack.len() >= 2 {
            self.window_stack[self.window_stack.len() - 2].top
        } else {
            self.main
        };
        unsafe {
            let _ = EnableWindow(parent, false);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        self.apply_pending_focus();
        self.modals.push(ModalState {
            top: hwnd,
            accepted: false,
            done: false,
        });
        unsafe {
            let mut msg = MSG::default();
            loop {
                let done = self.modals.last().map(|m| m.done).unwrap_or(true);
                if done || !IsWindow(Some(hwnd)).as_bool() {
                    break;
                }
                let got = GetMessageW(&mut msg, None, 0, 0);
                if !got.as_bool() {
                    break;
                }
                if msg.message == WM_TIMER {
                    DispatchMessageW(&msg);
                    continue;
                }
                if widgets::handle_shortcut_message(self, &msg) {
                    continue;
                }
                if !IsDialogMessageW(hwnd, &msg).as_bool() {
                    let _ = TranslateAcceleratorW(hwnd, self.haccel.unwrap_or_default(), &msg);
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        let state = self.modals.pop();
        unsafe {
            let _ = EnableWindow(parent, true);
            let _ = SetForegroundWindow(parent);
        }
        support::set_current_scale(support::scale_of(parent));
        state.map(|m| m.accepted).unwrap_or(false)
    }

    fn end_modal(&mut self, accept: bool) {
        let Some(modal) = self.modals.last_mut() else {
            return;
        };
        modal.accepted = accept;
        modal.done = true;
        unsafe {
            let _ = ShowWindow(modal.top, SW_HIDE);
            let _ = PostMessageW(Some(modal.top), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }

    fn install_shortcuts(&mut self, root: EltId, shortcuts: &[crate::shortcut::Shortcut]) {
        widgets::install_shortcuts(self, root, shortcuts);
    }

    fn install_menu_bar(&mut self, root: EltId, entries: &[crate::menu::MenuBarEntry]) {
        dialogs::menu_bar::install(self, root, entries);
    }

    fn install_tool_bar(&mut self, root: EltId, config: &crate::toolbar::ToolBarConfig) {
        dialogs::tool_bar::install(self, root, config);
    }

    fn install_tray_icon(&mut self, root: EltId, config: &crate::tray::TrayIconConfig) {
        dialogs::tray::install(self, root, config);
    }

    fn quit(&mut self) {
        self.quitting = true;
        unsafe { PostQuitMessage(0) };
    }
}

impl Backend for Win32Backend {
    fn set_event_handler<F>(&mut self, f: F)
    where
        F: FnMut(&mut Win32Backend, EltId, Event) + 'static,
    {
        self.event_handler = Some(Box::new(f));
        self.install_self();
    }

    fn unmask_event(&mut self, _id: EltId, _kind: EventKind) {}

    fn set_window_icon(&mut self, name: &str) {
        window::set_icon(self, name);
    }

    fn show_window(&mut self) {
        support::set_current_scale(support::scale_of(self.main));
        window::show(self);
        support::set_current_scale(support::scale_of(self.main));
    }

    fn run_event_loop(&mut self) {
        self.install_self();
        if let Some(path) = self.snapshot_path.clone() {
            let delay = std::env::var("RSFUSION_SNAPSHOT_DELAY")
                .ok()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(600);
            unsafe {
                // The message-only window is never disabled by a modal prompt,
                // so its timer still fires while a native or framework dialog
                // is running.
                let _id = SetTimer(Some(self.wake_hwnd), TIMER_SNAPSHOT, delay, None);
            }
            let _ = path;
        }
        unsafe {
            let mut msg = MSG::default();
            loop {
                let got = GetMessageW(&mut msg, None, 0, 0);
                if !got.as_bool() {
                    break;
                }
                if widgets::handle_shortcut_message(self, &msg) {
                    continue;
                }
                let target = self.current_top();
                if TranslateAcceleratorW(target, self.haccel.unwrap_or_default(), &msg) != 0 {
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                if self.quitting {
                    break;
                }
            }
        }
    }
}

impl Win32Backend {
    fn destroy_widget(&mut self, id: EltId) {
        let kind = self.kinds.get(&id).copied();
        let hwnd = self.widgets.get(&id).copied().unwrap_or_default();
        if kind == Some(WidgetKind::Window) {
            self.window_stack.retain(|e| e.node != Some(id));
        }
        if !hwnd.0.is_null() {
            if let Some(icon) = self.icons.remove(&id) {
                unsafe { icons::destroy_icon(icon) };
            }
            if let Some(dib) = self.image_dibs.remove(&id) {
                unsafe { icons::destroy_bitmap(dib) };
            }
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        self.spin_parts.remove(&id);
        self.widgets.remove(&id);
        self.kinds.remove(&id);
        self.hwnd_ids.remove(&(hwnd.0 as usize));
        self.texts.remove(&id);
        self.options.remove(&id);
        self.ranges.remove(&id);
        self.page_steps.remove(&id);
        self.decimals.remove(&id);
        self.orientations.remove(&id);
        self.tab_selected.remove(&id);
        self.colors.remove(&id);
        self.selections.remove(&id);
        self.sel_ranges.remove(&id);
        self.canvases.remove(&id);
        self.widget_shortcuts.remove(&id);
        self.image_sizes.remove(&id);
        self.progress_values.remove(&id);
        self.progress_text.remove(&id);
        self.geometry.remove(&id);
        widgets::forget(self, id);
        support::set_current_scale(support::scale_of(self.current_top()));
    }
}
