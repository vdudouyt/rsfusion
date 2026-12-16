//! A system-tray icon declared with `<TrayIcon>` at the root of a view.
//!
//! The native icon is `QSystemTrayIcon`; its menu entries reuse [`MenuItem`], so
//! an action carries the same name it would in a menu bar or context menu. An
//! entry can name its handler with `onpressed="#method"`, or leave a plain
//! action name for the controller's `handle_menu_action`.

use crate::menu::MenuItem;

#[derive(Clone, Debug, Default)]
pub struct TrayIconConfig {
    pub icon: Option<String>,
    pub tooltip: String,
    pub visible: bool,
    pub items: Vec<MenuItem>,
}

impl TrayIconConfig {
    pub fn new(icon: impl Into<String>, tooltip: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self {
            icon: Some(icon.into()),
            tooltip: tooltip.into(),
            visible: true,
            items,
        }
    }
}
