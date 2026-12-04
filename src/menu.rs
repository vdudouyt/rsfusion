use std::cell::Cell;

pub struct MenuItem {
    pub label: String,
    pub action: Option<String>,
    pub separator: bool,
    pub condition: Option<usize>,
}

impl std::fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuItem")
            .field("label", &self.label)
            .field("action", &self.action)
            .field("separator", &self.separator)
            .field("condition", &self.condition)
            .finish()
    }
}

impl MenuItem {
    pub fn separator() -> Self {
        Self {
            label: String::new(),
            action: None,
            separator: true,
            condition: None,
        }
    }
}

#[derive(Debug)]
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

#[derive(Debug)]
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
