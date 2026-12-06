//! System-tray icon and its menu.

use super::super::{icons, support, Win32Backend};
use crate::menu::MenuItem;
use crate::tray::TrayIconConfig;
use crate::tree::{EltId, Event};
use windows::Win32::UI::WindowsAndMessaging::{LoadIconW, HICON, IDI_APPLICATION};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_RBUTTONUP};

pub(crate) struct TrayState {
    pub id: u32,
    pub icon: HICON,
    pub owns_icon: bool,
    pub hwnd: windows::Win32::Foundation::HWND,
    pub items: Vec<MenuItem>,
    pub root: EltId,
    pub tip: String,
}

fn nid(backend: &Win32Backend, state: &TrayState) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = backend.main.0;
    nid.uID = state.id;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = super::super::WM_TRAY;
    nid.hIcon = state.icon.0;
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    let tip: Vec<u16> = state.tip.encode_utf16().take(127).collect();
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

pub(crate) fn install(backend: &mut Win32Backend, root: EltId, config: &TrayIconConfig) {
    let (icon, owns_icon) = match config.icon.as_deref().and_then(|name| {
        crate::icon::icon_bytes(name)
            .and_then(icons::Rgba::from_png)
            .and_then(|image| image.to_icon())
    }) {
        Some(icon) => (icon, true),
        None => {
            let icon = unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() };
            (icon, false)
        }
    };
    let id = backend.next_command_id;
    backend.next_command_id += 1;
    let state = TrayState {
        id,
        icon,
        owns_icon,
        hwnd: backend.main,
        items: config.items.clone(),
        root,
        tip: config.tooltip.clone(),
    };
    let data = nid(backend, &state);
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &data);
        Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
    if let Some(old) = backend.tray.replace(state) {
        remove(&old);
    }
    if !config.visible {
        if let Some(state) = &backend.tray {
            let data = nid(backend, state);
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &data);
            }
        }
    }
}

pub(crate) fn on_message(backend: &mut Win32Backend, lparam: windows::Win32::Foundation::LPARAM) {
    let msg = support::loword(lparam.0 as usize);
    if msg != WM_RBUTTONUP && msg != WM_CONTEXTMENU && msg != WM_LBUTTONDBLCLK {
        return;
    }
    let (items, root) = match &backend.tray {
        Some(tray) => (tray.items.clone(), tray.root),
        None => return,
    };
    if items.is_empty() {
        return;
    }
    let owner = backend.main;
    if let Some(index) = super::menu_bar::popup_at_cursor(backend, owner, &items) {
        if let Some(action) = items.get(index).and_then(|i| i.action.clone()) {
            backend.fire_event(root, Event::MenuAction(action));
        }
    }
}

pub(crate) fn remove(state: &TrayState) {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = state.hwnd.0;
    data.uID = state.id;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &data);
    }
    if state.owns_icon {
        unsafe { icons::destroy_icon(state.icon) };
    }
}
