//! Widget construction and per-widget property handling for the Win32 port.
//!
//! One `WidgetKind` lives in one file, mirroring the Qt5/AppKit ports. The
//! dispatch table here is the only place that knows about all of them.

pub(super) mod button;
pub(super) mod check_box;
pub(super) mod combo_box;
pub(super) mod date_picker;
pub(super) mod double_spin_box;
mod grid;
pub(super) mod group_box;
pub(super) mod h_line;
pub(super) mod hyperlink;
pub(super) mod image;
pub(super) mod list_box;
pub(super) mod progress_bar;
pub(super) mod radio_button;
pub(super) mod rich_text_area;
pub(super) mod scroll_bar;
pub(super) mod self_drawn;
pub(super) mod slider;
pub(super) mod spin_box;
pub(super) mod splitter;
pub(super) mod tab_bar;
pub(super) mod table;
pub(super) mod text;
pub(super) mod text_area;
pub(super) mod text_field;
pub(super) mod time_picker;
pub(super) mod tree;
pub(super) mod v_line;

use super::sm;
use super::support;
use super::Win32Backend;
use crate::tree::{EltId, WidgetKind};
use crate::types::QueryKind;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// The static-control style words live in `Win32_System_SystemServices`, which
// this port deliberately does not pull in; the stable values are spelled out
// here so the widget modules can keep the ordinary `use super::*` import.
pub(crate) const SS_LEFT: i32 = 0x0000;
pub(crate) const SS_CENTER: i32 = 0x0001;
pub(crate) const SS_RIGHT: i32 = 0x0002;
pub(crate) const SS_ETCHEDHORZ: i32 = 0x0010;
pub(crate) const SS_ETCHEDVERT: i32 = 0x0011;
pub(crate) const SS_NOPREFIX: i32 = 0x0080;
pub(crate) const SS_NOTIFY: i32 = 0x0100;
pub(crate) const SS_CENTERIMAGE: i32 = 0x0200;

/// `TBM_GETPOS` is a macro (`WM_USER`) in commctrl.h, so the generated bindings
/// do not export it. The value is stable.
pub(crate) const TBM_GETPOS: u32 = 0x0400;

/// Build the native control for `kind`. `Container` and `Spacer` return null;
/// they have no HWND of their own.
pub(crate) fn create(
    backend: &mut Win32Backend,
    id: EltId,
    parent: HWND,
    kind: WidgetKind,
) -> HWND {
    match kind {
        WidgetKind::Window | WidgetKind::Container | WidgetKind::Spacer => HWND::default(),
        WidgetKind::Button => button::create(backend, id, parent),
        WidgetKind::CheckBox => check_box::create(backend, id, parent),
        WidgetKind::RadioButton => radio_button::create(backend, id, parent),
        WidgetKind::Text => text::create(backend, id, parent),
        WidgetKind::Image => image::create(backend, id, parent),
        WidgetKind::Hyperlink => hyperlink::create(backend, id, parent),
        WidgetKind::TextField => text_field::create(backend, id, parent),
        WidgetKind::TextArea => text_area::create(backend, id, parent),
        WidgetKind::RichTextArea => rich_text_area::create(backend, id, parent),
        WidgetKind::ComboBox => combo_box::create(backend, id, parent),
        WidgetKind::ListBox => list_box::create(backend, id, parent),
        WidgetKind::TabBar => tab_bar::create(backend, id, parent),
        WidgetKind::GroupBox => group_box::create(backend, id, parent),
        WidgetKind::HLine => h_line::create(backend, id, parent),
        WidgetKind::VLine => v_line::create(backend, id, parent),
        WidgetKind::Slider => slider::create(backend, id, parent),
        WidgetKind::SpinBox => spin_box::create(backend, id, parent, false),
        WidgetKind::DoubleSpinBox => spin_box::create(backend, id, parent, true),
        WidgetKind::ProgressBar => progress_bar::create(backend, id, parent),
        WidgetKind::DatePicker => date_picker::create(backend, id, parent),
        WidgetKind::TimePicker => time_picker::create(backend, id, parent),
        WidgetKind::ScrollBar => scroll_bar::create(backend, id, parent),
        WidgetKind::SelfDrawn => self_drawn::create(backend, id, parent),
        WidgetKind::Splitter => splitter::create(backend, id, parent),
        WidgetKind::Table => table::create(backend, id, parent),
        WidgetKind::Tree => tree::create(backend, id, parent),
    }
}

pub(crate) fn query(
    backend: &Win32Backend,
    id: EltId,
    hwnd: HWND,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let kind = backend.kinds.get(&id).copied()?;
    match kind {
        WidgetKind::SelfDrawn => self_drawn::query(backend, id, what),
        WidgetKind::Image => image::query(backend, id, what),
        WidgetKind::ScrollBar => scroll_bar::query(backend, id, hwnd, what),
        WidgetKind::Table => table::query(backend, id, what),
        WidgetKind::Tree => tree::query(backend, id, what),
        WidgetKind::Splitter => None,
        _ => None,
    }
}

/// A font-metric estimate used when a native control has no useful hint yet.
/// Returns physical pixels; `Services::query` converts to logical.
pub(super) unsafe fn fallback_hint(
    _backend: &Win32Backend,
    hwnd: HWND,
    kind: Option<WidgetKind>,
    text: &str,
    what: QueryKind,
) -> (i32, i32) {
    // Measure with the font the control actually uses. The system message font
    // (`lfMessageFont`, applied by `apply_control_font`) is not the same as the
    // DEFAULT_GUI_FONT stock object, and the difference is enough to make a
    // label narrower than its own text and wrap it.
    let (dc, release) = if hwnd.0.is_null() {
        (GetDC(None), None)
    } else {
        (GetDC(Some(hwnd)), Some(hwnd))
    };
    let font = if hwnd.0.is_null() {
        GetStockObject(DEFAULT_GUI_FONT)
    } else {
        let font = sm(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).0;
        if font == 0 {
            GetStockObject(DEFAULT_GUI_FONT)
        } else {
            HGDIOBJ(font as *mut core::ffi::c_void)
        }
    };
    let old = SelectObject(dc, font);
    let mut size = SIZE::default();
    let wide = support::wide(text);
    let _ = GetTextExtentPoint32W(dc, &wide[..wide.len().saturating_sub(1)], &mut size);
    SelectObject(dc, old);
    match release {
        Some(hwnd) => ReleaseDC(Some(hwnd), dc),
        None => ReleaseDC(None, dc),
    };

    let line = size.cy.max(16);
    let text_w = size.cx.max(1);
    match kind {
        Some(WidgetKind::Button | WidgetKind::CheckBox | WidgetKind::RadioButton) => {
            (text_w + 24, line + 10)
        }
        Some(WidgetKind::Text | WidgetKind::Hyperlink) => (text_w + 4, line + 4),
        Some(WidgetKind::TextField | WidgetKind::SpinBox | WidgetKind::DoubleSpinBox) => {
            (150, line + 10)
        }
        Some(WidgetKind::ComboBox | WidgetKind::DatePicker | WidgetKind::TimePicker) => {
            (150, line + 12)
        }
        Some(
            WidgetKind::TextArea
            | WidgetKind::RichTextArea
            | WidgetKind::Table
            | WidgetKind::Tree
            | WidgetKind::ListBox,
        ) => {
            if what == QueryKind::MinSizeHint {
                (80, 60)
            } else {
                (240, 150)
            }
        }
        Some(WidgetKind::ProgressBar) => (100, 20),
        Some(WidgetKind::Slider) => (150, 20),
        Some(WidgetKind::ScrollBar) => (20, 100),
        Some(WidgetKind::Spacer) => (0, 0),
        Some(WidgetKind::HLine) => (0, 2),
        Some(WidgetKind::VLine) => (2, 0),
        Some(WidgetKind::SelfDrawn) => (100, 100),
        _ => (60, line + 6),
    }
}

pub(crate) fn on_size(backend: &mut Win32Backend, hwnd: HWND) {
    if let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) {
        match backend.kinds.get(&id).copied() {
            Some(WidgetKind::SpinBox | WidgetKind::DoubleSpinBox) => {
                spin_box::layout(backend, id, hwnd)
            }
            Some(WidgetKind::Table) => table::on_size(backend, id, hwnd),
            Some(WidgetKind::Tree) => tree::on_size(backend, id, hwnd),
            Some(WidgetKind::Splitter) => splitter::on_size(backend, id, hwnd),
            Some(WidgetKind::ProgressBar) => progress_bar::on_size(backend, hwnd),
            _ => {}
        }
    }
}

pub(crate) fn forget(backend: &mut Win32Backend, id: EltId) {
    table::forget(backend, id);
    tree::forget(backend, id);
    splitter::forget(backend, id);
    self_drawn::forget(backend, id);
}

pub(crate) fn set_cell(
    backend: &mut Win32Backend,
    table: EltId,
    child: EltId,
    row: usize,
    column: usize,
) {
    table::set_cell(backend, table, child, row, column);
}

pub(crate) fn install_shortcuts(
    backend: &mut Win32Backend,
    root: EltId,
    shortcuts: &[crate::shortcut::Shortcut],
) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let mut entries = Vec::with_capacity(shortcuts.len());
    for sc in shortcuts {
        let action = sc.action.clone().unwrap_or_default();
        let id = backend.next_command_id;
        backend.next_command_id += 1;
        backend.shortcut_actions.insert(id, action);
        let vk = match sc.key {
            crate::shortcut::Key::Char(c) => c.to_ascii_uppercase() as u16,
            crate::shortcut::Key::Delete => VK_DELETE.0,
            crate::shortcut::Key::Escape => VK_ESCAPE.0,
            crate::shortcut::Key::Enter => VK_RETURN.0,
            crate::shortcut::Key::Tab => VK_TAB.0,
            crate::shortcut::Key::Backspace => VK_BACK.0,
            crate::shortcut::Key::Insert => VK_INSERT.0,
            crate::shortcut::Key::Home => VK_HOME.0,
            crate::shortcut::Key::End => VK_END.0,
            crate::shortcut::Key::PageUp => VK_PRIOR.0,
            crate::shortcut::Key::PageDown => VK_NEXT.0,
            crate::shortcut::Key::Left => VK_LEFT.0,
            crate::shortcut::Key::Right => VK_RIGHT.0,
            crate::shortcut::Key::Up => VK_UP.0,
            crate::shortcut::Key::Down => VK_DOWN.0,
            crate::shortcut::Key::F1 => VK_F1.0,
            crate::shortcut::Key::F2 => VK_F2.0,
            crate::shortcut::Key::F3 => VK_F3.0,
            crate::shortcut::Key::F4 => VK_F4.0,
            crate::shortcut::Key::F5 => VK_F5.0,
            crate::shortcut::Key::F6 => VK_F6.0,
            crate::shortcut::Key::F7 => VK_F7.0,
            crate::shortcut::Key::F8 => VK_F8.0,
            crate::shortcut::Key::F9 => VK_F9.0,
            crate::shortcut::Key::F10 => VK_F10.0,
            crate::shortcut::Key::F11 => VK_F11.0,
            crate::shortcut::Key::F12 => VK_F12.0,
        };
        let mut flags = 0x01u8; // FVIRTKEY
        if sc.mods.ctrl {
            flags |= 0x08; // FCONTROL
        }
        if sc.mods.alt {
            flags |= 0x04; // FALT
        }
        if sc.mods.shift {
            flags |= 0x02; // FSHIFT
        }
        entries.push(ACCEL {
            fVirt: ACCEL_VIRT_FLAGS(flags),
            key: vk,
            cmd: id as u16,
        });
    }
    unsafe {
        if let Some(old) = backend.haccel.take() {
            let _ = DestroyAcceleratorTable(old);
        }
        if !entries.is_empty() {
            backend.haccel = CreateAcceleratorTableW(&entries).ok();
        }
    }
    let _ = root;
}

/// Create a plain child window of our own class. Used by custom-painted
/// controls and composites.
pub(crate) fn own_child(
    backend: &Win32Backend,
    parent: HWND,
    style: WINDOW_STYLE,
    ex: WINDOW_EX_STYLE,
) -> HWND {
    let empty = support::wide("");
    unsafe {
        CreateWindowExW(
            ex,
            super::window::class_ptr(),
            PCWSTR(empty.as_ptr()),
            style | WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("CreateWindowExW(child) failed")
    }
}

/// A stock-class child with an already-built style word.
pub(crate) fn stock_child(
    backend: &Win32Backend,
    parent: HWND,
    class: PCWSTR,
    style: WINDOW_STYLE,
    ex: WINDOW_EX_STYLE,
) -> HWND {
    let empty = support::wide("");
    unsafe {
        CreateWindowExW(
            ex,
            class,
            PCWSTR(empty.as_ptr()),
            style,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("CreateWindowExW(stock child) failed")
    }
}

pub(crate) fn set_text_normal(hwnd: HWND, text: &str) {
    let w = support::wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

pub(crate) fn get_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let got = unsafe { GetWindowTextW(hwnd, &mut buf) };
    unsafe { support::string_from_utf16(buf.as_ptr(), got.max(0) as usize) }
}

pub(crate) fn set_style_bits(hwnd: HWND, bits: i32, on: bool) {
    unsafe {
        let current = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let next = if on {
            current | bits as u32
        } else {
            current & !(bits as u32)
        };
        SetWindowLongW(hwnd, GWL_STYLE, next as i32);
    }
}

pub(crate) fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(crate) fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}
