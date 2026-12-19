//! Native menu bar built from the view's `<MenuBar>`.

use super::super::{icons, support, Win32Backend};
use crate::menu::{MenuBarEntry, MenuItem};
use crate::tree::EltId;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::UI::WindowsAndMessaging::*;

fn label_with_shortcut(item: &MenuItem) -> String {
    match &item.shortcut {
        Some(shortcut) if !shortcut.is_empty() => format!("{}\t{}", item.label, shortcut),
        _ => item.label.clone(),
    }
}

fn icon_bitmap(backend: &mut Win32Backend, name: &str) -> Option<HBITMAP> {
    let bytes = crate::icon::icon_bytes(name)?;
    let image = icons::Rgba::from_png(bytes)?;
    let bitmap = image.to_dib()?;
    backend.menu_bitmaps.push(bitmap);
    Some(bitmap)
}

fn append_items(backend: &mut Win32Backend, menu: HMENU, items: &[MenuItem]) {
    for item in items {
        if item.separator {
            unsafe {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            continue;
        }
        if !item.children.is_empty() {
            let Ok(submenu) = (unsafe { CreatePopupMenu() }) else {
                continue;
            };
            append_items(backend, submenu, &item.children);
            let label = support::wide(&label_with_shortcut(item));
            unsafe {
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP | MF_STRING,
                    submenu.0 as usize,
                    PCWSTR(label.as_ptr()),
                );
            }
            continue;
        }
        let id = backend.next_command_id;
        backend.next_command_id += 1;
        if let Some(action) = &item.action {
            backend.menu_actions.insert(id, action.clone());
        }
        let label = support::wide(&label_with_shortcut(item));
        unsafe {
            let _ = AppendMenuW(menu, MF_STRING, id as usize, PCWSTR(label.as_ptr()));
            if item.checked == Some(true) {
                CheckMenuItem(menu, id, (MF_BYCOMMAND | MF_CHECKED).0);
            }
            if let Some(icon) = &item.icon {
                if let Some(bitmap) = icon_bitmap(backend, icon) {
                    let _ = SetMenuItemBitmaps(menu, id, MF_BYCOMMAND, Some(bitmap), Some(bitmap));
                }
            }
        }
    }
}

pub(crate) fn install(backend: &mut Win32Backend, _root: EltId, entries: &[MenuBarEntry]) {
    let Ok(menu) = (unsafe { CreateMenu() }) else {
        return;
    };
    for entry in entries {
        let Ok(submenu) = (unsafe { CreatePopupMenu() }) else {
            continue;
        };
        append_items(backend, submenu, &entry.items);
        let label = support::wide(&entry.label);
        unsafe {
            let _ = AppendMenuW(
                menu,
                MF_POPUP | MF_STRING,
                submenu.0 as usize,
                PCWSTR(label.as_ptr()),
            );
        }
    }
    if let Some(old) = backend.main_menu.replace(menu) {
        unsafe {
            let _ = DestroyMenu(old);
        }
    }
    unsafe {
        let _ = SetMenu(backend.main, Some(menu));
        let _ = DrawMenuBar(backend.main);
    }
    super::super::window::resize_host(backend);
}

pub(crate) fn build_popup(backend: &mut Win32Backend, items: &[MenuItem]) -> (HMENU, Vec<u32>) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return (HMENU::default(), Vec::new());
    };
    // One slot per top-level item: separators and submenu placeholders get 0
    // so a selected command still indexes the original items slice correctly.
    let ids = crate::menu::popup_command_ids(items, || {
        let id = backend.next_command_id;
        backend.next_command_id += 1;
        id
    });
    for (item, &id) in items.iter().zip(ids.iter()) {
        if item.separator {
            unsafe {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            continue;
        }
        if !item.children.is_empty() {
            let (submenu, _) = build_popup(backend, &item.children);
            let label = support::wide(&item.label);
            unsafe {
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP | MF_STRING,
                    submenu.0 as usize,
                    PCWSTR(label.as_ptr()),
                );
            }
            continue;
        }
        let label = support::wide(&label_with_shortcut(item));
        unsafe {
            let _ = AppendMenuW(menu, MF_STRING, id as usize, PCWSTR(label.as_ptr()));
            if item.checked == Some(true) {
                CheckMenuItem(menu, id, (MF_BYCOMMAND | MF_CHECKED).0);
            }
        }
    }
    debug_assert_eq!(ids.len(), items.len());
    (menu, ids)
}

/// Show a popup menu at the cursor and return the selected top-level item.
pub(crate) fn popup_at_cursor(
    backend: &mut Win32Backend,
    owner: HWND,
    items: &[MenuItem],
) -> Option<usize> {
    let (menu, ids) = build_popup(backend, items);
    if menu.0.is_null() {
        return None;
    }
    let mut pt = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            None,
            owner,
            None,
        )
        .0 as u32;
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        crate::menu::popup_command_index(&ids, cmd)
    }
}
