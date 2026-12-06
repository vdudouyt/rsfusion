use super::super::{support, Win32Backend};
use crate::ports::MsgBoxKind;
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn show(backend: &Win32Backend, kind: MsgBoxKind, title: &str, msg: &str) {
    let text = support::wide(msg);
    let caption = support::wide(title);
    let icon = match kind {
        MsgBoxKind::Info => MB_ICONINFORMATION,
        MsgBoxKind::Warning => MB_ICONWARNING,
        MsgBoxKind::Error => MB_ICONERROR,
    };
    unsafe {
        MessageBoxW(
            Some(backend.current_top()),
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_OK | icon,
        );
    }
}

pub(crate) fn confirm(backend: &Win32Backend, title: &str, msg: &str) -> bool {
    let text = support::wide(msg);
    let caption = support::wide(title);
    let result = unsafe {
        MessageBoxW(
            Some(backend.current_top()),
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    result == IDYES
}
