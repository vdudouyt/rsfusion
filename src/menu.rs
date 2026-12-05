use std::cell::Cell;

/// One entry in a menu. A separator is the same shape with `separator` set, so a
/// menu's items are one list rather than two.
#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub action: Option<String>,
    pub separator: bool,
    /// An absolute `.png` path or a theme icon name.
    pub icon: Option<String>,
    /// Portable QKeySequence text, e.g. `"Ctrl+O"`.
    pub shortcut: Option<String>,
    /// Hover help, used by toolbars and tray menus.
    pub tooltip: Option<String>,
    /// `Some` makes the entry a checkable action with that initial state.
    pub checked: Option<bool>,
    /// A nested menu, shown as a submenu when non-empty.
    pub children: Vec<MenuItem>,
    /// Index of a view condition guarding the entry; carried, not yet applied.
    pub condition: Option<usize>,
}

impl MenuItem {
    /// A plain action. The argument is stored only when it is not empty.
    pub fn new(label: impl Into<String>, action: impl Into<String>) -> Self {
        let action = action.into();
        Self {
            label: label.into(),
            action: (!action.is_empty()).then_some(action),
            separator: false,
            icon: None,
            shortcut: None,
            tooltip: None,
            checked: None,
            children: Vec::new(),
            condition: None,
        }
    }

    pub fn separator() -> Self {
        Self {
            label: String::new(),
            action: None,
            separator: true,
            icon: None,
            shortcut: None,
            tooltip: None,
            checked: None,
            children: Vec::new(),
            condition: None,
        }
    }

    /// A nested menu. The parent item has no action of its own; Qt opens the
    /// submenu from the arrow beside it.
    pub fn submenu(label: impl Into<String>, children: Vec<MenuItem>) -> Self {
        let mut item = Self::new(label, "");
        item.children = children;
        item
    }

    pub fn children(mut self, children: Vec<MenuItem>) -> Self {
        self.children = children;
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
}

#[derive(Clone, Debug)]
pub struct Menu {
    pub id: String,
    pub items: Vec<MenuItem>,
}

impl Menu {
    pub fn new(id: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self {
            id: id.into(),
            items,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MenuBarEntry {
    pub label: String,
    pub items: Vec<MenuItem>,
}

impl MenuBarEntry {
    pub fn new(label: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self {
            label: label.into(),
            items,
        }
    }
}

pub fn show_context_menu(items: &[MenuItem]) -> Option<usize> {
    crate::ports::with_services(|s| s.show_context_menu(items))
}

thread_local! {
    static PENDING_CONTEXT_MENU: Cell<Option<usize>> = const { Cell::new(None) };
}

pub fn request_context_menu(menu_index: usize) {
    PENDING_CONTEXT_MENU.with(|c| c.set(Some(menu_index)));
}

pub fn take_pending_context_menu() -> Option<usize> {
    PENDING_CONTEXT_MENU.with(|c| c.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_submenu_keeps_its_children_and_has_no_action() {
        let item = MenuItem::submenu(
            "&Log",
            vec![
                MenuItem::new("Show", "log_show"),
                MenuItem::separator(),
                MenuItem::new("Critical Messages", "log_critical").icon("check.png"),
            ],
        )
        .icon("help-contents.png");

        assert!(item.action.is_none());
        assert_eq!(item.children.len(), 3);
        assert!(item.children[1].separator);
        assert_eq!(item.children[2].icon.as_deref(), Some("check.png"));
    }
}
