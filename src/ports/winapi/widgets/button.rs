use super::super::icons;
use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &mut Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32);
    stock(backend, parent, WC_BUTTON, style)
}

fn stock(backend: &Win32Backend, parent: HWND, class: PCWSTR, style: WINDOW_STYLE) -> HWND {
    super::stock_child(backend, parent, class, style, WINDOW_EX_STYLE(0))
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Icon, PropValue::Text(name)) => {
            if let Some(bytes) = crate::icon::icon_bytes(name) {
                if let Some(image) = icons::Rgba::from_png(bytes) {
                    if let Some(icon) = image.to_icon() {
                        if let Some(old) = backend.icons.insert(id, icon) {
                            unsafe { icons::destroy_icon(old) };
                        }
                        // An icon-only button needs BS_ICON to have a content
                        // size at all: without it the classic control lays out
                        // no text and paints no image. A button that also has
                        // text keeps the style off, which is the combination
                        // that renders both.
                        let icon_only = super::get_text(hwnd).is_empty();
                        set_style_bits(hwnd, BS_ICON, icon_only);
                        unsafe {
                            SendMessageW(
                                hwnd,
                                BM_SETIMAGE,
                                Some(WPARAM(IMAGE_ICON.0 as usize)),
                                Some(LPARAM(icon.0 as isize)),
                            );
                        }
                        invalidate(hwnd);
                    }
                }
            }
            true
        }
        (PropKind::Flat, PropValue::Bool(flat)) => {
            set_style_bits(hwnd, BS_FLAT, *flat);
            invalidate(hwnd);
            true
        }
        (PropKind::Down, PropValue::Bool(down)) => {
            send(hwnd, BM_SETSTATE, usize::from(*down), 0);
            true
        }
        (PropKind::Default, PropValue::Bool(default)) => {
            set_style_bits(hwnd, BS_DEFPUSHBUTTON, *default);
            set_style_bits(hwnd, BS_PUSHBUTTON, !*default);
            true
        }
        (PropKind::IconSize, PropValue::Int(_)) => true,
        _ => false,
    }
}
