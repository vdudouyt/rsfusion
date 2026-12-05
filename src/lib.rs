// `unsafe` is allowed only in `ports/`, the native backend boundary; the same
// rule is enforced package-wide (tests, examples, build script) from Cargo.toml.
#![deny(unsafe_code)]

pub mod core;
pub mod icon;
pub mod decl;
pub mod types;
pub mod tree;
pub mod ui;
pub mod layout;
pub mod ports;
pub mod runner;
pub mod msgbox;
pub mod dialog;
pub mod filedialog;
pub mod clipboard;
pub mod menu;
pub mod shortcut;
pub mod mpsc;
pub mod canvas;
pub mod panic_guard;

pub use dialog::{dialog, run_dialog, dialog_accept, dialog_cancel, current_window_handle};
pub use types::{WindowConfig, WindowHandle};
pub use icon::{
    IconBytesProvider, clear_icon_bytes_provider, resolve_path, set_icon_bytes_provider,
    set_icon_root,
};
pub use ports::MsgBoxKind;
pub use menu::{Menu, MenuItem, MenuBarEntry, show_context_menu};
pub use shortcut::{Key, Modifiers, Shortcut};
pub use dialog::DialogOutcome;
pub use canvas::{Canvas, SelfDrawn};
pub use mpsc::{channel, Receiver, Sender, Waker};
pub use ui::{ImageBuffer, ImageData};
pub use core::{Callback, Children, RowCallback, Scalar, Widget, WidgetInstance};

/// The active style's object name. Valid once a backend exists, such as inside
/// [`core::View::prepare`].
pub fn style_name() -> String {
    crate::ports::with_services(|services| services.style_name())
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
