use super::super::{support, Win32Backend};
use super::*;
use crate::canvas::DrawCommand;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND) -> HWND {
    let hwnd = own_child(backend, parent, WS_VISIBLE, WINDOW_EX_STYLE(0));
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
    if what == QueryKind::MinSizeHint {
        return Some((0, 0));
    }
    backend
        .canvases
        .get(&id)
        .map(|(w, h, _)| (*w, *h))
        .filter(|(w, h)| *w > 0 || *h > 0)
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

unsafe fn draw_commands(hdc: HDC, hwnd: HWND, commands: &[DrawCommand], scale: f32) {
    let mut stroke = COLORREF(0);
    let mut fill = COLORREF(0xffffff);
    let mut width = 1i32;
    let mut pen = CreatePen(PS_SOLID, 1, stroke);
    let mut brush = CreateSolidBrush(fill);
    let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
    let old_brush = SelectObject(hdc, HGDIOBJ(brush.0));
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
            DrawCommand::Text { x, y, text } => {
                SetTextColor(hdc, stroke);
                let w = support::wide(text);
                let _ = TextOutW(hdc, s(*x), s(*y), &w[..w.len() - 1]);
            }
        }
    }
    let _ = SelectObject(hdc, old_pen);
    let _ = SelectObject(hdc, old_brush);
    let _ = DeleteObject(HGDIOBJ(pen.0));
    let _ = DeleteObject(HGDIOBJ(brush.0));
}

pub(crate) fn on_message(
    _backend: &mut Win32Backend,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
