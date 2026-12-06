use super::super::icons;
use super::super::Win32Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    // Deliberately not `BS_AUTORADIOBUTTON`: every radio in a flat hierarchy
    // shares one parent, and Win32 would then group them all together. The model
    // (`checked=` on the same field) is the group.
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_RADIOBUTTON as u32);
    super::stock_child(backend, parent, WC_BUTTON, style, WINDOW_EX_STYLE(0))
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
                        unsafe {
                            SendMessageW(
                                hwnd,
                                BM_SETIMAGE,
                                Some(WPARAM(IMAGE_ICON.0 as usize)),
                                Some(LPARAM(icon.0 as isize)),
                            );
                        }
                    }
                }
            }
            true
        }
        _ => false,
    }
}
