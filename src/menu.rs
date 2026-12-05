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
    /// `Some` makes the entry a checkable action with that initial state.
    pub checked: Option<bool>,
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
            checked: None,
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
            checked: None,
            condition: None,
        }
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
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
