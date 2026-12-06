use super::super::support;
use windows::Win32::Foundation::{HANDLE, HWND};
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
