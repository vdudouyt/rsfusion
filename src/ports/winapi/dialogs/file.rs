//! Open/save/folder dialogs.

use super::super::{support, Win32Backend};
use std::path::PathBuf;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Shell::*;

fn filter_string(filter: &str) -> Vec<u16> {
    let mut out = Vec::new();
    let mut any = false;
    for group in filter.split(";;") {
        let group = group.trim();
        if group.is_empty() {
            continue;
        }
        let (name, pattern) = match (group.find('('), group.rfind(')')) {
            (Some(a), Some(b)) if b > a => (
                group[..a].trim().to_string(),
                group[a + 1..b].trim().to_string(),
            ),
            _ => (group.to_string(), "*.*".to_string()),
        };
        let pattern = if pattern.is_empty() {
            "*.*".to_string()
        } else if pattern.contains(' ') {
            pattern.split_whitespace().collect::<Vec<_>>().join(";")
        } else {
            pattern
        };
        out.extend(name.encode_utf16());
        out.push(0);
        out.extend(pattern.encode_utf16());
        out.push(0);
        any = true;
    }
    if !any {
        out.extend("All files".encode_utf16());
        out.push(0);
        out.extend("*.*".encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

fn run(backend: &Win32Backend, title: &str, filter: &str, save: bool) -> Option<PathBuf> {
    let mut file = vec![0u16; 32768];
    let caption = support::wide(title);
    let filt = filter_string(filter);
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = backend.current_top().0;
    ofn.lpstrFilter = filt.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = caption.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_PATHMUSTEXIST;
    if save {
        ofn.Flags |= OFN_OVERWRITEPROMPT;
    } else {
        ofn.Flags |= OFN_FILEMUSTEXIST;
    }
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok == 0 {
        return None;
    }
    let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    let s = String::from_utf16_lossy(&file[..len]);
    (!s.is_empty()).then(|| PathBuf::from(s))
}

pub(crate) fn open(backend: &Win32Backend, title: &str, filter: &str) -> Option<PathBuf> {
    run(backend, title, filter, false)
}

pub(crate) fn save(backend: &Win32Backend, title: &str, filter: &str) -> Option<PathBuf> {
    run(backend, title, filter, true)
}

pub(crate) fn pick_directory(backend: &Win32Backend, title: &str) -> Option<PathBuf> {
    let mut display = vec![0u16; 260];
    let caption = support::wide(title);
    let mut bi: BROWSEINFOW = unsafe { std::mem::zeroed() };
    bi.hwndOwner = backend.current_top().0;
    bi.pszDisplayName = display.as_mut_ptr();
    bi.lpszTitle = caption.as_ptr();
    bi.ulFlags = 0x0001 | 0x0040; // BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE
    let pidl = unsafe { SHBrowseForFolderW(&bi) };
    if pidl.is_null() {
        return None;
    }
    let mut path = vec![0u16; 260];
    let ok = unsafe { SHGetPathFromIDListW(pidl, path.as_mut_ptr()) };
    unsafe { CoTaskMemFree(pidl as *const core::ffi::c_void) };
    if ok == 0 {
        return None;
    }
    let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Some(PathBuf::from(String::from_utf16_lossy(&path[..len])))
}
