use super::super::{support, Win32Backend};
use super::*;
use crate::canvas::DrawCommand;
use crate::input::{InputEvent, InputModifiers, KeyEvent, MouseButton};
use crate::shortcut::Key;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use std::sync::OnceLock;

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
    let theme = crate::theme::cached_shared();
    unsafe {
        let (hdc, ps, mem, bmp, old) = backend.begin_paint(hwnd);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let bg = support::colorref(theme.palette.background).unwrap_or(COLORREF(0xffffff));
        let brush = CreateSolidBrush(bg);
        FillRect(mem, &r, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
        SetBkMode(mem, TRANSPARENT);
        draw_commands(mem, hwnd, commands, scale, theme.as_ref());
        backend.end_paint(hwnd, hdc, &ps, mem, bmp, old);
    }
    LRESULT(0)
}

/// The actual UI face configured by Windows (NONCLIENTMETRICS lfMessageFont),
/// cached because canvas text can redraw often.
fn ui_face_name() -> &'static str {
    static FACE: OnceLock<String> = OnceLock::new();
    FACE.get_or_init(|| {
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
            let name = String::from_utf16_lossy(&ncm.lfMessageFont.lfFaceName[..len]);
            if !name.is_empty() {
                return name;
            }
        }
        "Segoe UI".to_string()
    })
    .as_str()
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
    let family = font.family.trim();
    let face_name = if family.eq_ignore_ascii_case("monospace") {
        lf.lfPitchAndFamily = FF_MODERN.0 | 1; // FIXED_PITCH | FF_MODERN
        "Consolas"
    } else if family.is_empty()
        || family.eq_ignore_ascii_case("sans-serif")
        || family.eq_ignore_ascii_case("system-ui")
    {
        ui_face_name()
    } else {
        family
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

fn create_pen(color: COLORREF, logical_width: i32, scale: f32) -> HPEN {
    let physical = support::logical_to_physical(logical_width.max(1), scale).max(1);
    unsafe { CreatePen(PS_SOLID, physical, color) }
}

unsafe fn save_hdc_clip(hdc: HDC) -> Option<HRGN> {
    let rgn = CreateRectRgn(0, 0, 0, 0);
    if GetClipRgn(hdc, rgn) == 1 {
        Some(rgn)
    } else {
        let _ = DeleteObject(HGDIOBJ(rgn.0));
        None
    }
}

unsafe fn restore_hdc_clip(hdc: HDC, saved: Option<HRGN>) {
    let _ = SelectClipRgn(hdc, saved);
    if let Some(rgn) = saved {
        let _ = DeleteObject(HGDIOBJ(rgn.0));
    }
}

unsafe fn draw_canvas_image(
    hdc: HDC,
    image: &crate::canvas::RgbaImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f32,
) {
    if image.is_empty() || w <= 0 || h <= 0 {
        return;
    }
    let Ok(width) = i32::try_from(image.width()) else {
        return;
    };
    let Ok(height) = i32::try_from(image.height()) else {
        return;
    };
    let Ok(bytes) = u32::try_from(image.rgba().len()) else {
        return;
    };
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: bytes,
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let Ok(dib) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        return;
    };
    if bits.is_null() {
        let _ = DeleteObject(HGDIOBJ(dib.0));
        return;
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u8, image.rgba().len());
    for (dst, src) in dst.chunks_exact_mut(4).zip(image.rgba().chunks_exact(4)) {
        let a = src[3] as u32;
        dst[0] = ((src[2] as u32 * a + 127) / 255) as u8;
        dst[1] = ((src[1] as u32 * a + 127) / 255) as u8;
        dst[2] = ((src[0] as u32 * a + 127) / 255) as u8;
        dst[3] = src[3];
    }

    let src = CreateCompatibleDC(Some(hdc));
    let old = SelectObject(src, HGDIOBJ(dib.0));
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let dw = support::logical_to_physical(w, scale).max(1);
    let dh = support::logical_to_physical(h, scale).max(1);
    let old_mode = SetStretchBltMode(hdc, HALFTONE);
    let _ = SetBrushOrgEx(hdc, 0, 0, None);
    let _ = AlphaBlend(
        hdc,
        support::logical_to_physical(x, scale),
        support::logical_to_physical(y, scale),
        dw,
        dh,
        src,
        0,
        0,
        width,
        height,
        blend,
    );
    let _ = SetStretchBltMode(hdc, STRETCH_BLT_MODE(old_mode));
    SelectObject(src, old);
    let _ = DeleteDC(src);
    let _ = DeleteObject(HGDIOBJ(dib.0));
}

unsafe fn draw_commands(
    hdc: HDC,
    hwnd: HWND,
    commands: &[DrawCommand],
    scale: f32,
    theme: &crate::theme::Theme,
) {
    let mut stroke = support::colorref(theme.palette.foreground).unwrap_or(COLORREF(0));
    let mut fill = support::colorref(theme.palette.background).unwrap_or(COLORREF(0xffffff));
    let mut width = 1i32;
    let mut pen = create_pen(stroke, width, scale);
    let mut brush = CreateSolidBrush(fill);
    let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
    let old_brush = SelectObject(hdc, HGDIOBJ(brush.0));
    let old_font = SelectObject(hdc, GetStockObject(DEFAULT_GUI_FONT));
    let mut current_font: Option<HFONT> = None;
    let mut current_ascent = font_ascent(hdc);
    let mut clip_stack: Vec<Option<HRGN>> = Vec::new();
    let s = |v: i32| support::logical_to_physical(v, scale);

    for command in commands {
        match command {
            DrawCommand::Clear(color) => {
                let c = support::colorref(*color)
                    .unwrap_or_else(|| support::colorref(theme.palette.background).unwrap_or(COLORREF(0xffffff)));
                let mut full = RECT::default();
                let _ = GetClientRect(hwnd, &mut full);
                let saved = save_hdc_clip(hdc);
                let _ = SelectClipRgn(hdc, None);
                let clear = CreateSolidBrush(c);
                FillRect(hdc, &full, clear);
                let _ = DeleteObject(HGDIOBJ(clear.0));
                restore_hdc_clip(hdc, saved);
            }
            DrawCommand::SetColor(color) => {
                stroke = support::colorref(*color)
                    .unwrap_or_else(|| support::colorref(theme.palette.foreground).unwrap_or(COLORREF(0)));
                let _ = SelectObject(hdc, old_pen);
                let _ = DeleteObject(HGDIOBJ(pen.0));
                pen = create_pen(stroke, width, scale);
                SelectObject(hdc, HGDIOBJ(pen.0));
            }
            DrawCommand::SetFill(color) => {
                fill = support::colorref(*color)
                    .unwrap_or_else(|| support::colorref(theme.palette.background).unwrap_or(COLORREF(0xffffff)));
                let _ = SelectObject(hdc, old_brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                brush = CreateSolidBrush(fill);
                SelectObject(hdc, HGDIOBJ(brush.0));
            }
            DrawCommand::SetStrokeWidth(w) => {
                width = (*w).max(1);
                let _ = SelectObject(hdc, old_pen);
                let _ = DeleteObject(HGDIOBJ(pen.0));
                pen = create_pen(stroke, width, scale);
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
                    let _ = Rectangle(hdc, s(*x), s(*y), s(x.saturating_add(*w)), s(y.saturating_add(*h)));
                    SelectObject(hdc, old);
                } else {
                    let old = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                    let _ = Rectangle(hdc, s(*x), s(*y), s(x.saturating_add(*w)), s(y.saturating_add(*h)));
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
                    let _ = Ellipse(hdc, s(*x), s(*y), s(x.saturating_add(*w)), s(y.saturating_add(*h)));
                    SelectObject(hdc, old);
                } else {
                    let old = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                    let _ = Ellipse(hdc, s(*x), s(*y), s(x.saturating_add(*w)), s(y.saturating_add(*h)));
                    SelectObject(hdc, old);
                }
            }
            DrawCommand::RoundRect {
                x,
                y,
                w,
                h,
                radius,
                fill: do_fill,
            } => {
                let left = s(*x);
                let top = s(*y);
                let right = s(x.saturating_add(*w));
                let bottom = s(y.saturating_add(*h));
                let corner = s((*radius).max(0).saturating_mul(2)).max(0);
                if *do_fill {
                    let old = SelectObject(hdc, GetStockObject(NULL_PEN));
                    let _ = RoundRect(hdc, left, top, right, bottom, corner, corner);
                    SelectObject(hdc, old);
                } else {
                    let old = SelectObject(hdc, GetStockObject(NULL_BRUSH));
                    let _ = RoundRect(hdc, left, top, right, bottom, corner, corner);
                    SelectObject(hdc, old);
                }
            }
            DrawCommand::PushClip { x, y, w, h } => {
                let saved = save_hdc_clip(hdc);
                if *w <= 0 || *h <= 0 {
                    let _ = IntersectClipRect(hdc, 0, 0, 0, 0);
                } else {
                    let _ = IntersectClipRect(
                        hdc,
                        s(*x),
                        s(*y),
                        s(x.saturating_add(*w)),
                        s(y.saturating_add(*h)),
                    );
                }
                clip_stack.push(saved);
            }
            DrawCommand::PopClip => {
                if let Some(saved) = clip_stack.pop() {
                    restore_hdc_clip(hdc, saved);
                }
            }
            DrawCommand::Image {
                image,
                x,
                y,
                w,
                h,
            } => {
                draw_canvas_image(hdc, image, *x, *y, *w, *h, scale);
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
    while let Some(saved) = clip_stack.pop() {
        restore_hdc_clip(hdc, saved);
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
