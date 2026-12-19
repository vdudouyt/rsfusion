use super::super::{support, Win32Backend};
use super::*;
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_sys::Win32::UI::Shell::ShellExecuteW;

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE((SS_LEFT | SS_NOTIFY | SS_NOPREFIX) as u32);
    let hwnd = super::stock_child(backend, parent, WC_STATIC, style, WINDOW_EX_STYLE(0));
    // Links are blue unless the template explicitly chooses a colour.
    backend.colors.entry(id).or_default().0 = Color::Blue;
    hwnd
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    _hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Href, PropValue::Text(url)) = (prop, value) {
        // `options` is unused for a hyperlink; keeping the target there avoids a
        // second map whose lifetime would be identical.
        backend.options.insert(id, vec![url.clone()]);
        return true;
    }
    false
}

#[allow(dead_code)]
pub(crate) fn activate(backend: &Win32Backend, id: EltId) {
    let Some(url) = backend.options.get(&id).and_then(|v| v.first()).cloned() else {
        return;
    };
    if url.is_empty() {
        return;
    }
    let op = support::wide("open");
    let target = support::wide(&url);
    unsafe {
        ShellExecuteW(
            backend.current_top().0,
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}
