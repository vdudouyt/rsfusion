use super::super::{support, Win32Backend};
use super::*;
use crate::canvas::DrawCommand;
use crate::input::{InputEvent, InputModifiers, KeyEvent, MouseButton};
use crate::shortcut::Key;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND) -> HWND {
    let hwnd = own_child(
        backend,
        parent,
        WS_VISIBLE | WS_TABSTOP | WS_CLIPCHILDREN,
        WINDOW_EX_STYLE(0),
    );
    backend
        .roles
        .insert(hwnd.0 as usize, super::super::Role::SelfDrawn);
    backend.canvases.remove(&id);
    hwnd
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Canvas, PropValue::Canvas(w, h, commands)) = (prop, value) {
        backend.canvases.insert(id, (*w, *h, commands.clone()));
        invalidate(hwnd);
        return true;
    }
    false
}

pub(crate) fn query(backend: &Win32Backend, id: EltId, what: QueryKind) -> Option<(i32, i32)> {
    let canvas = backend
        .canvases
        .get(&id)
        .map(|(w, h, _)| (*w, *h))
        .filter(|(w, h)| *w > 0 || *h > 0);
    if what == QueryKind::MinSizeHint {
        return Some(canvas.map(|(w, h)| (w.min(80), h.min(48))).unwrap_or((0, 0)));
    }
    canvas
}

pub(crate) fn forget(backend: &mut Win32Backend, id: EltId) {
    backend.canvases.remove(&id);
}

pub(crate) fn paint(backend: &Win32Backend, hwnd: HWND) -> LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return LRESULT(0);
    };
    let Some((_, _, commands)) = backend.canvases.get(&id) else {
        return LRESULT(0);
    };
    let scale = support::scale_of(hwnd);
    unsafe {
        let (hdc, ps, mem, bmp, old) = backend.begin_paint(hwnd);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(mem, &r, GetSysColorBrush(COLOR_WINDOW));
        SetBkMode(mem, TRANSPARENT);
        draw_commands(mem, hwnd, commands, scale);
        backend.end_paint(hwnd, hdc, &ps, mem, bmp, old);
    }
    LRESULT(0)
}

/// Create a GDI font from a canvas font description. The caller selects it
/// into a memory DC and owns the HFONT (delete with `DeleteObject`).
pub(crate) fn canvas_font(font: &crate::canvas::FontSpec, scale: f32) -> HFONT {
    let px = if font.size > 0 {
        support::logical_to_physical(font.size, scale).max(1)
    } else {
        support::logical_to_physical(12, scale).max(1)
    };
    let mut lf = LOGFONTW::default();
    lf.lfHeight = -px;
    lf.lfWeight = if font.bold { 700 } else { 400 };
    lf.lfItalic = if font.italic { 1 } else { 0 };
    lf.lfUnderline = if font.underline { 1 } else { 0 };
    lf.lfCharSet = DEFAULT_CHARSET;
    lf.lfQuality = DEFAULT_QUALITY;
    let face_name = if font.family.is_empty() || font.family.eq_ignore_ascii_case("monospace") {
        lf.lfPitchAndFamily = FF_MODERN.0 | 1; // FIXED_PITCH
        "Consolas"
    } else {
        font.family.as_str()
    };
    let face: Vec<u16> = face_name.encode_utf16().take(31).collect();
    for (dst, src) in lf.lfFaceName.iter_mut().zip(face.into_iter()) {
        *dst = src;
    }
    unsafe { CreateFontIndirectW(&lf) }
}

unsafe fn font_ascent(dc: HDC) -> i32 {
    let mut tm = TEXTMETRICW::default();
    let _ = GetTextMetricsW(dc, &mut tm);
    tm.tmAscent
}

unsafe fn draw_commands(hdc: HDC, hwnd: HWND, commands: &[DrawCommand], scale: f32) {
    let mut stroke = COLORREF(0);
    let mut fill = COLORREF(0xffffff);
    let mut width = 1i32;
    let mut pen = CreatePen(PS_SOLID, 1, stroke);
    let mut brush = CreateSolidBrush(fill);
    let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
    let old_brush = SelectObject(hdc, HGDIOBJ(brush.0));
    let old_font = SelectObject(hdc, GetStockObject(DEFAULT_GUI_FONT));
    let mut current_font: Option<HFONT> = None;
    let mut current_ascent = font_ascent(hdc);
    let s = |v: i32| support::logical_to_physical(v, scale);

    for command in commands {
        match command {
            DrawCommand::Clear(color) => {
                let c = support::colorref(*color).unwrap_or(COLORREF(0xffffff));
                let mut full = RECT::default();
                let _ = GetClientRect(hwnd, &mut full);
                let clear = CreateSolidBrush(c);
                FillRect(hdc, &full, clear);
                let _ = DeleteObject(HGDIOBJ(clear.0));
            }
            DrawCommand::SetColor(color) => {
                stroke = support::colorref(*color).unwrap_or(COLORREF(0));
                let _ = SelectObject(hdc, old_pen);
                let _ = DeleteObject(HGDIOBJ(pen.0));
                pen = CreatePen(PS_SOLID, width.max(1), stroke);
                SelectObject(hdc, HGDIOBJ(pen.0));
            }
            DrawCommand::SetFill(color) => {
                fill = support::colorref(*color).unwrap_or(COLORREF(0xffffff));
                let _ = SelectObject(hdc, old_brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                brush = CreateSolidBrush(fill);
                SelectObject(hdc, HGDIOBJ(brush.0));
            }
            DrawCommand::SetStrokeWidth(w) => {
                width = (*w).max(1);
                let _ = SelectObject(hdc, old_pen);
                let _ = DeleteObject(HGDIOBJ(pen.0));
                pen = CreatePen(PS_SOLID, width, stroke);
                SelectObject(hdc, HGDIOBJ(pen.0));
            }
            DrawCommand::Line { x1, y1, x2, y2 } => {
                let _ = MoveToEx(hdc, s(*x1), s(*y1), None);
                let _ = LineTo(hdc, s(*x2), s(*y2));
            }
            DrawCommand::Rect {
                x,
                y,
                w,
                h,
                fill: do_fill,
            } => {
                if *do_fill {
                    let old = SelectObject(hdc, GetStockObject(NULL_PEN));
                    let _ = Rectangle(hdc, s(*x), s(*y), s(x + w), s(y + h));
                    SelectObject(hdc, old);
                } else {
                    let old = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                    let _ = Rectangle(hdc, s(*x), s(*y), s(x + w), s(y + h));
                    SelectObject(hdc, old);
                }
            }
            DrawCommand::Ellipse {
                x,
                y,
                w,
                h,
                fill: do_fill,
            } => {
                if *do_fill {
                    let old = SelectObject(hdc, GetStockObject(NULL_PEN));
                    let _ = Ellipse(hdc, s(*x), s(*y), s(x + w), s(y + h));
                    SelectObject(hdc, old);
                } else {
                    let old = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                    let _ = Ellipse(hdc, s(*x), s(*y), s(x + w), s(y + h));
                    SelectObject(hdc, old);
                }
            }
            DrawCommand::SetFont(font) => {
                if let Some(old) = current_font.take() {
                    let _ = SelectObject(hdc, old_font);
                    let _ = DeleteObject(HGDIOBJ(old.0));
                }
                let font = canvas_font(font, scale);
                SelectObject(hdc, HGDIOBJ(font.0));
                current_font = Some(font);
                current_ascent = font_ascent(hdc);
            }
            DrawCommand::Text { x, y, text } => {
                SetTextColor(hdc, stroke);
                let w = support::wide(text);
                let _ = TextOutW(
                    hdc,
                    s(*x),
                    s(*y) - current_ascent,
                    &w[..w.len() - 1],
                );
            }
        }
    }
    let _ = SelectObject(hdc, old_pen);
    let _ = SelectObject(hdc, old_brush);
    let _ = DeleteObject(HGDIOBJ(pen.0));
    let _ = DeleteObject(HGDIOBJ(brush.0));
    if let Some(font) = current_font {
        let _ = SelectObject(hdc, old_font);
        let _ = DeleteObject(HGDIOBJ(font.0));
    } else {
        let _ = SelectObject(hdc, old_font);
    }
}

fn modifiers() -> InputModifiers {
    let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(vk.0 as i32) < 0 };
    InputModifiers {
        ctrl: down(VK_CONTROL),
        shift: down(VK_SHIFT),
        alt: down(VK_MENU),
        meta: down(VK_LWIN) || down(VK_RWIN),
    }
}

fn named_key(vk: u16) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk) {
        VK_ESCAPE => Key::Escape,
        VK_TAB => Key::Tab,
        VK_BACK => Key::Backspace,
        VK_RETURN => Key::Enter,
        VK_INSERT => Key::Insert,
        VK_DELETE => Key::Delete,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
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

thread_local! {
    static HIGH_SURROGATE: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
}

fn pointer_position(hwnd: HWND, lparam: LPARAM, scale: f32) -> (i32, i32) {
    let x = support::physical_to_logical((lparam.0 & 0xffff) as i16 as i32, scale);
    let y = support::physical_to_logical(((lparam.0 >> 16) & 0xffff) as i16 as i32, scale);
    let _ = hwnd;
    (x, y)
}

pub(crate) fn on_message(
    backend: &mut Win32Backend,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let scale = support::scale_of(hwnd);
    match msg {
        WM_GETDLGCODE => LRESULT((DLGC_WANTALLKEYS | DLGC_WANTCHARS | DLGC_WANTARROWS | 2) as isize),
        WM_SETFOCUS => {
            backend.fire_event(id, Event::Input(InputEvent::Focus(true)));
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            backend.fire_event(id, Event::Input(InputEvent::Focus(false)));
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u16;
            let mods = modifiers();
            if let Some(key) = named_key(vk) {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Key(KeyEvent {
                        key,
                        modifiers: mods,
                        text: String::new(),
                        repeat: (lparam.0 & (1 << 30)) != 0,
                    })),
                );
                return LRESULT(0);
            }
            // Ctrl+Alt is commonly AltGr on Windows keyboard layouts; leave it
            // to TranslateMessage so the layout produces its composed WM_CHAR.
            if (mods.ctrl && !mods.alt) || mods.meta {
                if (b'A' as u16..=b'Z' as u16).contains(&vk) {
                    let ch = (vk as u8 as char).to_ascii_lowercase();
                    backend.fire_event(
                        id,
                        Event::Input(InputEvent::Key(KeyEvent {
                            key: Key::Char(ch),
                            modifiers: mods,
                            text: String::new(),
                            repeat: (lparam.0 & (1 << 30)) != 0,
                        })),
                    );
                    return LRESULT(0);
                }
            }
            // Let TranslateMessage turn printable keys into WM_CHAR, which
            // already reflects the OS keyboard layout and dead-key handling.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CHAR => {
            let unit = wparam.0 as u16;
            if unit >= 0x20 && unit != 0x7f {
                let mods = modifiers();
                let ch = if (0xD800..=0xDBFF).contains(&unit) {
                    HIGH_SURROGATE.with(|c| c.set(unit));
                    return LRESULT(0);
                } else if (0xDC00..=0xDFFF).contains(&unit) {
                    let hi = HIGH_SURROGATE.with(|c| c.replace(0));
                    let cp = 0x1_0000
                        + (((hi as u32 - 0xD800) << 10) | (unit as u32 - 0xDC00));
                    char::from_u32(cp).unwrap_or('\u{fffd}')
                } else {
                    char::from_u32(unit as u32).unwrap_or('\u{fffd}')
                };
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Key(KeyEvent {
                        key: Key::Char(ch),
                        modifiers: mods,
                        text: ch.to_string(),
                        repeat: false,
                    })),
                );
            }
            LRESULT(0)
        }
        WM_UNICHAR => {
            let unit = wparam.0 as u32;
            if unit == 0xffff {
                return LRESULT(1);
            }
            if let Some(ch) = char::from_u32(unit) {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Key(KeyEvent {
                        key: Key::Char(ch),
                        modifiers: modifiers(),
                        text: ch.to_string(),
                        repeat: false,
                    })),
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
            let (x, y) = pointer_position(hwnd, lparam, scale);
            backend.fire_event(
                id,
                Event::Input(InputEvent::MouseDown {
                    x,
                    y,
                    button: MouseButton::Left,
                }),
            );
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = pointer_position(hwnd, lparam, scale);
            backend.fire_event(
                id,
                Event::Input(InputEvent::MouseUp {
                    x,
                    y,
                    button: MouseButton::Left,
                }),
            );
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = pointer_position(hwnd, lparam, scale);
            backend.fire_event(id, Event::Input(InputEvent::MouseMove { x, y }));
            LRESULT(0)
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            backend.fire_event(id, Event::Input(InputEvent::MouseLeave));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xffff) as i16 as i32;
            let mut pt = POINT {
                x: (lparam.0 & 0xffff) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xffff) as i16 as i32,
            };
            unsafe {
                let _ = ScreenToClient(hwnd, &mut pt);
            }
            let steps = if delta >= 120 || delta <= -120 {
                delta / 120
            } else if delta > 0 {
                1
            } else if delta < 0 {
                -1
            } else {
                0
            };
            backend.fire_event(
                id,
                Event::Input(InputEvent::Wheel {
                    x: support::physical_to_logical(pt.x, scale),
                    y: support::physical_to_logical(pt.y, scale),
                    delta_x: 0,
                    delta_y: steps,
                }),
            );
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
