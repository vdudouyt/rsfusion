// `unsafe` is allowed only in `ports/`, the native backend boundary; the same
// rule is enforced package-wide (tests, examples, build script) from Cargo.toml.
#![deny(unsafe_code)]

//! Reactive native look & feel UI framework for Rust.
//!
//! For the full guide, see [the handbook](crate::handbook): the XML dialect,
//! widget reference, state model, dialogs and platform notes.

// The derive macros emit paths rooted at `rsfusion::`, so make that name resolve
// inside the crate itself as well (needed to compile and document `widgets`).
extern crate self as rsfusion;

// The handbook is ordinary GitHub-flavoured Markdown. Keeping it in its own
// module puts the whole guide in the rustdoc sidebar without turning the crate
// root into one long page.
#[doc = include_str!("../docs/handbook.md")]
pub mod handbook {}

pub mod canvas;
pub mod clipboard;
pub mod colordialog;
pub mod core;
pub mod decl;
pub mod dialog;
pub mod filedialog;
pub mod fontdialog;
mod icon;
pub mod inputdialog;
pub mod layout;
pub mod menu;
pub mod mpsc;
pub mod msgbox;
pub mod panic_guard;
pub mod ports;
pub mod progressdialog;
pub mod runner;
pub mod shortcut;
pub mod toolbar;
pub mod tray;
pub mod tree;
pub mod types;
pub mod ui;
pub mod widgets;

pub use canvas::{Canvas, SelfDrawn};
pub use core::{Callback, Children, RowCallback, Scalar, Widget, WidgetInstance};
pub use dialog::DialogOutcome;
pub use dialog::{current_window_handle, dialog, dialog_accept, dialog_cancel, run_dialog};
pub use menu::{show_context_menu, Menu, MenuBarEntry, MenuItem};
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
