// `unsafe` is allowed only in `ports/`, the native backend boundary; the same
// rule is enforced package-wide (tests, examples, build script) from Cargo.toml.
#![deny(unsafe_code)]

// `#[derive(Widget)]` emits fully-qualified `widgetlab::…` paths so a widget can be
// declared in any crate. The built-in widgets in `src/widgets/` use that same
// derive from inside this crate, where `widgetlab` would otherwise not resolve —
// this alias makes it resolve to ourselves.
extern crate self as widgetlab;

pub mod core;
pub mod types;
pub mod tree;
pub mod ui;
pub mod layout;
pub mod ports;
pub mod runner;
pub mod widgets;
pub mod msgbox;
pub mod dialog;
pub mod filedialog;
pub mod clipboard;
pub mod menu;
pub mod shortcut;
pub mod mpsc;
pub mod canvas;
pub mod panic_guard;

pub use dialog::{dialog, dialog_accept, dialog_cancel, current_window_handle};
pub use types::{WindowConfig, WindowHandle};
pub use ports::MsgBoxKind;
pub use menu::{Menu, MenuItem, MenuBarEntry, show_context_menu};
pub use shortcut::{Key, Modifiers, Shortcut};
pub use dialog::DialogOutcome;
pub use canvas::{Canvas, SelfDrawn};
pub use mpsc::{channel, Sender, Receiver};
pub use ui::{ImageBuffer, ImageData};
pub use core::{Callback, Children, RowCallback, Scalar, Widget, WidgetInstance};
