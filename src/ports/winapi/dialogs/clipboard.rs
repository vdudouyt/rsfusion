use super::super::support;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

pub(crate) fn set_text(text: &str) {
    unsafe {
        if OpenClipboard(Some(HWND::default())).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let wide = support::wide(text);
        let bytes = wide.len() * std::mem::size_of::<u16>();
        if let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
            let ptr = GlobalLock(handle) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                let _ = GlobalUnlock(handle);
                let _ = SetClipboardData(13, Some(HANDLE(handle.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

pub(crate) fn get_text() -> Option<String> {
    unsafe {
        if OpenClipboard(Some(HWND::default())).is_err() {
            return None;
        }
        let result = GetClipboardData(13).ok().and_then(|handle| {
            let handle = HGLOBAL(handle.0);
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let max_len = GlobalSize(handle) / std::mem::size_of::<u16>();
            let mut len = 0;
            while len < max_len && *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(handle);
            (!text.is_empty()).then_some(text)
        });
        let _ = CloseClipboard();
        result
    }
}
