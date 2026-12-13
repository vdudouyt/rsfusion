use super::super::{icons, support, Win32Backend};
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND) -> HWND {
    let hwnd = own_child(backend, parent, WS_VISIBLE, WINDOW_EX_STYLE(0));
    backend
        .roles
        .insert(hwnd.0 as usize, super::super::Role::Image);
    let _ = id;
    hwnd
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Text, PropValue::Text(name)) = (prop, value) {
        backend.texts.insert(id, name.clone());
        if let Some(bytes) = crate::icon::icon_bytes(name) {
            if let Some(image) = icons::Rgba::from_png(bytes) {
                backend.image_sizes.insert(id, (image.width, image.height));
                if let Some(dib) = image.to_premultiplied_dib() {
                    if let Some(old) = backend.image_dibs.insert(id, dib) {
                        unsafe { icons::destroy_bitmap(old) };
                    }
                }
            }
        }
        invalidate(hwnd);
        return true;
    }
    false
}

pub(crate) fn query(backend: &Win32Backend, id: EltId, what: QueryKind) -> Option<(i32, i32)> {
    let text = backend.texts.get(&id)?;
    let bytes = crate::icon::icon_bytes(text)?;
    let image = icons::Rgba::from_png(bytes)?;
    if what == QueryKind::MinSizeHint {
        Some((0, 0))
    } else {
        let scale = backend.scale();
        Some((
            support::physical_to_logical(image.width, scale),
            support::physical_to_logical(image.height, scale),
        ))
    }
}

pub(crate) fn paint(backend: &Win32Backend, hwnd: HWND) -> windows::Win32::Foundation::LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return windows::Win32::Foundation::LRESULT(0);
    };
    unsafe {
        let (hdc, ps, mem, bmp, old) = backend.begin_paint(hwnd);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let bg = backend
            .colors
            .get(&id)
            .map(|colors| colors.1)
            .unwrap_or(crate::types::Color::Inherit);
        if let Some(color) = support::colorref(bg) {
            let brush = CreateSolidBrush(color);
            FillRect(mem, &r, brush);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        } else {
            FillRect(mem, &r, GetSysColorBrush(COLOR_WINDOW));
        }
        if let Some(&dib) = backend.image_dibs.get(&id) {
            let (iw, ih) = backend
                .image_sizes
                .get(&id)
                .copied()
                .unwrap_or((r.right - r.left, r.bottom - r.top));
            let w = iw.max(1).min((r.right - r.left).max(1));
            let h = ih.max(1).min((r.bottom - r.top).max(1));
            let src = CreateCompatibleDC(Some(mem));
            let old_src = SelectObject(src, HGDIOBJ(dib.0));
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            if !AlphaBlend(mem, 0, 0, w, h, src, 0, 0, iw, ih, blend).as_bool() {
                let _ = BitBlt(mem, 0, 0, w, h, Some(src), 0, 0, SRCCOPY);
            }
            SelectObject(src, old_src);
            let _ = DeleteDC(src);
        }
        backend.end_paint(hwnd, hdc, &ps, mem, bmp, old);
    }
    windows::Win32::Foundation::LRESULT(0)
}

pub(crate) fn on_message(
    _backend: &mut Win32Backend,
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
