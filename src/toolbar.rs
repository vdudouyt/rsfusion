//! A window toolbar declared with `<ToolBar>` at the root of a view.
//!
//! The bar itself is native (`QToolBar`); its children are actions, reusing the
//! same [`MenuItem`] shape as menus and context menus so an entry can move
//! between a menu, a toolbar and a tray menu without changing its description.

use crate::menu::MenuItem;

#[derive(Clone, Debug, Default)]
pub struct ToolBarConfig {
    /// The toolbar's window title, also used by the "show/hide toolbar" menu.
    pub label: String,
    /// An optional icon for the toolbar handle/context menu.
    pub icon: Option<String>,
    /// `top` (the default), `bottom`, `left` or `right`.
    pub position: String,
    pub hidden: bool,
    pub items: Vec<MenuItem>,
}

impl ToolBarConfig {
    pub fn new(label: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            position: "top".to_string(),
            hidden: false,
            items,
        }
    }
}
