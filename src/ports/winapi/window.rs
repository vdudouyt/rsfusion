//! Window class registration, top-level window creation, and the shared
//! `wndproc` every window of ours runs through.

use super::support;
use super::*;

use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS, PW_CLIENTONLY};
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::WindowsAndMessaging::*;

static CLASS: OnceLock<Vec<u16>> = OnceLock::new();

pub(super) fn class_ptr() -> PCWSTR {
    let data = CLASS.get_or_init(|| support::wide(super::CLASS_NAME));
    PCWSTR(data.as_ptr())
}

pub(super) fn register_class(hinstance: HINSTANCE) {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    if REGISTERED.get().is_some() {
        return;
    }
    unsafe {
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let icon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon,
            hCursor: cursor,
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: class_ptr(),
            hIconSm: icon,
        };
        let atom = RegisterClassExW(&wc);
        assert_ne!(atom, 0, "RegisterClassExW failed");
    }
    let _ = REGISTERED.set(());
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let result = crate::panic_guard::guard(|| {
        if let Some(backend) = backend_mut() {
            backend.handle_message(hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    });
    result.unwrap_or(LRESULT(0))
}

pub(super) fn create(backend: &mut Win32Backend, id: EltId) {
    // The first Window node is the main window. The native top-level and its
    // content host already exist; the node just claims them.
    let is_main = backend
        .window_stack
        .first()
        .map(|e| e.node.is_none())
        .unwrap_or(false);
    if is_main {
        if let Some(entry) = backend.window_stack.first_mut() {
            entry.node = Some(id);
        }
        backend.widgets.insert(id, backend.host);
        backend.kinds.insert(id, WidgetKind::Window);
        backend.hwnd_ids.insert(backend.host.0 as usize, id);
        support::set_current_scale(support::scale_of(backend.current_top()));
        return;
    }

    let parent = backend.current_top();
    let title = support::wide("");
    let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
    let ex = WS_EX_COMPOSITED | WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT | WS_EX_WINDOWEDGE;
    let dialog = unsafe {
        CreateWindowExW(
            ex,
            class_ptr(),
            PCWSTR(title.as_ptr()),
            style,
            0,
            0,
            420,
            320,
            Some(parent),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("CreateWindowExW(dialog) failed")
    };
    backend.roles.insert(dialog.0 as usize, Role::Dialog);
    backend.widgets.insert(id, dialog);
    backend.kinds.insert(id, WidgetKind::Window);
    backend.hwnd_ids.insert(dialog.0 as usize, id);
    backend.window_stack.push(WindowEntry {
        top: dialog,
        host: HWND::default(),
        node: Some(id),
        on_screen: false,
        min: (0, 0),
    });
    support::set_current_scale(support::scale_of(dialog));
}

pub(super) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    _hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Title, PropValue::Text(s)) => {
            set_title(backend, s);
            true
        }
        (PropKind::Geometry, PropValue::Rect(r)) => {
            backend.apply_geometry(id, *r);
            true
        }
        (PropKind::MinimumSize, PropValue::Rect(r)) => {
            backend.apply_minimum_size(id, *r);
            true
        }
        _ => false,
    }
}

pub(super) fn set_title(backend: &Win32Backend, title: &str) {
    let w = support::wide(title);
    unsafe {
        let _ = SetWindowTextW(backend.current_top(), PCWSTR(w.as_ptr()));
    }
}

pub(super) fn set_icon(backend: &mut Win32Backend, name: &str) {
    let Some(bytes) = crate::icon::icon_bytes(name) else {
        return;
    };
    let Some(image) = icons::Rgba::from_png(bytes) else {
        return;
    };
    let Some(icon) = image.to_icon() else {
        return;
    };
    super::sm(
        backend.main,
        WM_SETICON,
        WPARAM(ICON_BIG as usize),
        LPARAM(icon.0 as isize),
    );
    super::sm(
        backend.main,
        WM_SETICON,
        WPARAM(ICON_SMALL as usize),
        LPARAM(icon.0 as isize),
    );
    backend.window_icons.push(icon);
}

pub(super) fn resize_host(backend: &Win32Backend) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(backend.main, &mut r);
    }
    let h = (r.bottom - r.top - backend.toolbar_height).max(0);
    unsafe {
        let _ = SetWindowPos(
            backend.host,
            None,
            0,
            backend.toolbar_height,
            r.right - r.left,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub(super) fn show(backend: &mut Win32Backend) {
    let (w, mut h) = backend.main_client;
    let w = w.max(backend.toolbar_width);
    h += backend.toolbar_height;
    let scale = support::scale_of(backend.main);
    let style = unsafe { WINDOW_STYLE(GetWindowLongW(backend.main, GWL_STYLE) as u32) };
    let ex = unsafe { WINDOW_EX_STYLE(GetWindowLongW(backend.main, GWL_EXSTYLE) as u32) };
    let mut r = RECT {
        left: 0,
        top: 0,
        right: support::logical_to_physical(w, scale),
        bottom: support::logical_to_physical(h, scale),
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(
            &mut r,
            style,
            backend.main_menu.is_some(),
            ex,
            (scale * 96.0) as u32,
        );
        let _ = SetWindowPos(
            backend.main,
            None,
            0,
            0,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = ShowWindow(backend.main, SW_SHOW);
        let _ = UpdateWindow(backend.main);
        let _ = SetForegroundWindow(backend.main);
        // An explicit `focus=` wins; otherwise give a self-drawn input surface
        // initial keyboard focus so typing works without clicking it first.
        if !backend.apply_pending_focus() {
            if let Some(hwnd) = backend
                .kinds
                .iter()
                .find(|(id, kind)| {
                    **kind == WidgetKind::SelfDrawn && backend.widgets.contains_key(id)
                })
                .and_then(|(id, _)| backend.widgets.get(id).copied())
            {
                if !hwnd.0.is_null() {
                    let _ = SetFocus(Some(hwnd));
                }
            }
        }
    }
    if let Some(entry) = backend.window_stack.first_mut() {
        entry.on_screen = true;
    }
    backend.invalidate_content();
}

pub(super) fn snapshot_argument() -> Option<std::path::PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--rsfusion-snapshot" {
            return args.next().map(std::path::PathBuf::from);
        }
    }
    None
}

pub(super) unsafe fn write_snapshot(backend: &Win32Backend, path: &std::path::Path) {
    // A modal prompt is not in the window stack, and a native colour/font
    // chooser is not ours at all. `GetLastActivePopup` walks the owner chain,
    // so it finds the prompt/dialog without depending on which window this
    // non-interactive session happens to call foreground.
    let mut hwnd = backend.current_top();
    let popup = GetLastActivePopup(hwnd);
    if !popup.0.is_null() {
        hwnd = popup;
    }
    let foreground = GetForegroundWindow();
    if hwnd == backend.current_top() && !foreground.0.is_null() {
        let mut pid = 0u32;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        if pid == std::process::id() {
            hwnd = foreground;
        }
    }
    let mut r = RECT::default();
    if GetClientRect(hwnd, &mut r).is_err() {
        return;
    }
    let w = (r.right - r.left).max(1);
    let h = (r.bottom - r.top).max(1);
    let screen = GetDC(Some(hwnd));
    let mem = CreateCompatibleDC(Some(screen));
    let bmp = CreateCompatibleBitmap(screen, w, h);
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    // PrintWindow asks the window and its children to render, which is also the
    // only path that sees the DWM-composed result of `WS_EX_COMPOSITED`. The
    // direct blit stays as a fallback for Wine and very old Windows builds.
    let flags = PRINT_WINDOW_FLAGS(PW_CLIENTONLY.0 | PW_RENDERFULLCONTENT);
    if !PrintWindow(hwnd, mem, flags).as_bool() {
        let _ = BitBlt(mem, 0, 0, w, h, Some(screen), 0, 0, SRCCOPY);
    }

    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let got = GetDIBits(
        mem,
        bmp,
        0,
        h as u32,
        Some(pixels.as_mut_ptr() as *mut core::ffi::c_void),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    ReleaseDC(Some(hwnd), screen);
    if got == 0 {
        return;
    }
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 0xff;
    }
    let file = match std::fs::File::create(path) {
        Ok(f) => f,
        Err(_) => return,
    };
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Ok(mut writer) = encoder.write_header() {
        let _ = writer.write_image_data(&pixels);
    }
}
