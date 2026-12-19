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
use crate::shortcut::Key;
use crate::tree::{EltId, Event, WidgetKind};
use crate::types::QueryKind;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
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
        WidgetKind::SelfDrawn => None,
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

fn named_shortcut_key(vk: u16) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk) {
        VK_BACK => Key::Backspace,
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_END => Key::End,
        VK_HOME => Key::Home,
        VK_LEFT => Key::Left,
        VK_UP => Key::Up,
        VK_RIGHT => Key::Right,
        VK_DOWN => Key::Down,
        VK_INSERT => Key::Insert,
        VK_DELETE => Key::Delete,
        VK_F1 => Key::F1,
        VK_F2 => Key::F2,
        VK_F3 => Key::F3,
        VK_F4 => Key::F4,
        VK_F5 => Key::F5,
        VK_F6 => Key::F6,
        VK_F7 => Key::F7,
        VK_F8 => Key::F8,
        VK_F9 => Key::F9,
        VK_F10 => Key::F10,
        VK_F11 => Key::F11,
        VK_F12 => Key::F12,
        _ => return None,
    })
}

/// Translate a key-down message into the character the active keyboard layout
/// produces with its current Shift state. Ctrl/Alt/Win are cleared so command
/// chords still resolve the layout's base/shifted symbol (for example Ctrl+/
/// matches `Key::Char('/')`), while Shift stays set so shifted punctuation
/// (`?`, `+`, …) differs from its unshifted key.
fn layout_char(vk: u16, lparam: LPARAM) -> Option<char> {
    unsafe {
        let mut state = [0u8; 256];
        if GetKeyboardState(&mut state).is_err() {
            return None;
        }
        for key in [
            VK_CONTROL,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_MENU,
            VK_LMENU,
            VK_RMENU,
            VK_LWIN,
            VK_RWIN,
        ] {
            state[key.0 as usize] = 0;
        }
        let scan = ((lparam.0 >> 16) & 0xff) as u32;
        let mut buf = [0u16; 4];
        let count = ToUnicodeEx(
            vk as u32,
            scan,
            &state,
            &mut buf,
            0x0004, // leave the kernel dead-key/keyboard state untouched
            Some(GetKeyboardLayout(0)),
        );
        if count <= 0 {
            return None;
        }
        let ch = char::decode_utf16(buf[..count as usize].iter().copied())
            .next()?
            .ok()?;
        (!ch.is_control()).then_some(ch)
    }
}

fn fallback_char_from_vk(vk: u16) -> Option<char> {
    match VIRTUAL_KEY(vk) {
        VK_SPACE => Some(' '),
        VIRTUAL_KEY(v) if (0x41..=0x5A).contains(&v) => {
            Some((v as u8 as char).to_ascii_lowercase())
        }
        VIRTUAL_KEY(v) if (0x30..=0x39).contains(&v) => {
            Some((b'0' + (v - 0x30) as u8) as char)
        }
        VIRTUAL_KEY(v) if (0x60..=0x69).contains(&v) => {
            Some((b'0' + (v - 0x60) as u8) as char)
        }
        VK_ADD => Some('+'),
        VK_SUBTRACT => Some('-'),
        VK_DECIMAL => Some('.'),
        VK_DIVIDE => Some('/'),
        VK_MULTIPLY => Some('*'),
        _ => None,
    }
}

fn shortcut_key_from_message(vk: u16, lparam: LPARAM) -> Option<Key> {
    if let Some(key) = named_shortcut_key(vk) {
        return Some(key);
    }
    layout_char(vk, lparam)
        .or_else(|| fallback_char_from_vk(vk))
        .map(Key::Char)
}

fn shortcut_modifiers() -> (bool, bool, bool, bool) {
    let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(vk.0 as i32) < 0 };
    (
        down(VK_CONTROL),
        down(VK_SHIFT),
        down(VK_MENU),
        down(VK_LWIN) || down(VK_RWIN),
    )
}

mod ime {
    use std::ffi::c_void;
    #[link(name = "imm32")]
    extern "system" {
        fn ImmGetContext(hwnd: *mut c_void) -> *mut c_void;
        fn ImmReleaseContext(hwnd: *mut c_void, himc: *mut c_void) -> i32;
        fn ImmGetCompositionStringW(
            himc: *mut c_void,
            index: u32,
            buf: *mut c_void,
            len: u32,
        ) -> i32;
    }

    pub(super) fn is_composing(hwnd: super::HWND) -> bool {
        unsafe {
            let himc = ImmGetContext(hwnd.0);
            if himc.is_null() {
                return false;
            }
            // GCS_COMPSTR = 0x0008; a positive size means marked text exists.
            let bytes = ImmGetCompositionStringW(
                himc,
                0x0008,
                std::ptr::null_mut(),
                0,
            );
            let _ = ImmReleaseContext(hwnd.0, himc);
            bytes > 0
        }
    }
}

/// Intercept a focused widget's key-down before `TranslateMessage` turns it
/// into `WM_CHAR` / the edit control inserts a newline. Returns true when a
/// matching widget-scoped shortcut consumed the message.
pub(crate) fn handle_shortcut_message(
    backend: &mut Win32Backend,
    msg: &MSG,
) -> bool {
    if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
        return false;
    }
    if backend.widget_shortcuts.is_empty() {
        return false;
    }
    // Skip layout translation entirely for keys delivered outside any target.
    let owned = backend.widget_shortcuts.iter().any(|(&id, shortcuts)| {
        !shortcuts.is_empty()
            && backend.widgets.get(&id).is_some_and(|&target| {
                !target.0.is_null()
                    && (target == msg.hwnd
                        || unsafe { IsChild(target, msg.hwnd).as_bool() })
            })
    });
    if !owned {
        return false;
    }
    let vk = msg.wParam.0 as u16;
    let Some(key) = shortcut_key_from_message(vk, msg.lParam) else {
        return false;
    };
    if ime::is_composing(msg.hwnd) {
        return false;
    }
    let (ctrl, shift, alt, meta) = shortcut_modifiers();
    let mut chosen: Option<(EltId, String, HWND)> = None;
    for (&id, shortcuts) in &backend.widget_shortcuts {
        if shortcuts.is_empty() {
            continue;
        }
        let Some(&target) = backend.widgets.get(&id) else {
            continue;
        };
        if target.0.is_null() {
            continue;
        }
        let exact = target == msg.hwnd;
        let owns = exact || unsafe { IsChild(target, msg.hwnd).as_bool() };
        if !owns {
            continue;
        }
        for shortcut in shortcuts {
            let Some(action) = shortcut.action.as_ref() else {
                continue;
            };
            if shortcut.matches_pressed(key, ctrl, shift, alt, meta) {
                let replace = match chosen {
                    None => true,
                    Some((_, _, best)) => crate::shortcut::target_precedes(
                        exact,
                        best == msg.hwnd,
                        unsafe { IsChild(best, target).as_bool() },
                        unsafe { IsChild(target, best).as_bool() },
                    ),
                };
                if replace {
                    chosen = Some((id, action.clone(), target));
                }
                break;
            }
        }
    }
    if let Some((id, action, _)) = chosen {
        backend.fire_event(id, Event::Shortcut(action));
        true
    } else {
        false
    }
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


#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[test]
    fn named_and_fallback_key_mapping_covers_enter_and_basic_printable_keys() {
        assert_eq!(named_shortcut_key(VK_RETURN.0), Some(Key::Enter));
        assert_eq!(fallback_char_from_vk(b'A' as u16), Some('a'));
        assert_eq!(fallback_char_from_vk(0x39), Some('9'));
        assert_eq!(fallback_char_from_vk(VK_SPACE.0), Some(' '));
    }
}
