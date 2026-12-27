// `unsafe` is allowed only in `ports/`, the native backend boundary; the same
// rule is enforced package-wide (tests, examples, build script) from Cargo.toml.
#![deny(unsafe_code)]

// The handbook is ordinary GitHub-flavoured Markdown. Including it as the crate
// docs makes `cargo doc` and docs.rs open directly on the guide.
#![doc = include_str!("../docs/handbook.md")]

// The derive macros emit paths rooted at `rsfusion::`, so make that name resolve
// inside the crate itself as well (needed to compile and document `widgets`).
extern crate self as rsfusion;

pub mod canvas;
pub mod clipboard;
pub mod colordialog;
pub mod core;
pub mod decl;
pub mod dialog;
pub mod filedialog;
pub mod fontdialog;
mod icon;
pub mod input;
pub mod inputdialog;
pub mod layout;
pub mod menu;
pub mod mpsc;
pub mod msgbox;
pub mod panic_guard;
pub mod ports;
pub mod progressdialog;
mod repeat;
pub mod runner;
pub mod shortcut;
#[doc(hidden)]
pub mod table;
pub mod theme;
pub mod toolbar;
pub mod tray;
pub mod tree;
pub mod types;
pub mod ui;
pub mod widgets;

pub use canvas::{Canvas, RgbaImage, SelfDrawn};
pub use theme::{Palette, Theme};
pub use input::{InputEvent, InputModifiers, KeyEvent, MouseButton};
pub use core::{Callback, Children, EventCallback, EventQueue, RowCallback, Scalar, Widget, WidgetInstance};
pub use dialog::DialogOutcome;
pub use dialog::{current_window_handle, dialog, dialog_accept, dialog_cancel, run_dialog};
pub use menu::{
    filter_menu_items, show_context_menu, Menu, MenuBarEntry, MenuContext, MenuItem, MenuWhen,
};
pub use mpsc::{channel, Receiver, Sender, Waker};
pub use ports::MsgBoxKind;
pub use progressdialog::ProgressDialog;
pub use shortcut::{Key, Modifiers, Shortcut};
pub use toolbar::ToolBarConfig;
pub use tray::TrayIconConfig;
pub use types::{Font, WindowConfig, WindowHandle};
pub use ui::{ImageBuffer, ImageData};

/// The active style's object name. Valid once a backend exists, such as inside
/// [`core::View::prepare`].
pub fn style_name() -> String {
    crate::ports::with_services(|services| services.style_name())
}

/// Open an external URL with the platform's default handler. Used for
/// `<Hyperlink>` clicks that do not install an `onclick` callback.
pub fn open_url(url: &str) {
    if url.is_empty() || url == "#" {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "haiku")]
    {
        let _ = std::process::Command::new("open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(rsfusion_ios)]
    {
        crate::ports::ios::open_url(url);
    }
    #[cfg(rsfusion_android)]
    {
        crate::ports::android::open_url(url);
    }
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "haiku"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    {
        let _ = std::process::Command::new("xdg-open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = url;
    }
}

/// Ask the active backend how large a button with this configuration would be.
/// Valid once a backend exists, such as inside [`core::View::prepare`].
pub fn natural_button_size(
    text: Option<&str>,
    icon: Option<&str>,
    icon_size: i32,
    flat: bool,
) -> (i32, i32) {
    crate::ports::with_services(|services| {
        services.natural_button_size(text, icon, icon_size, flat)
    })
}
