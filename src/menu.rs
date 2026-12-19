use std::cell::Cell;

/// The context attached to a context-menu request and delivered to typed
/// `#[ContextMenu]` action handlers.
///
/// `row` is `Some(index)` when the pointer was over a table/tree row and
/// `None` for an empty-area or outside-row right-click.
///
/// `x`/`y` are optional, best-effort pointer hints and are **backend-specific**,
/// not normalized across ports: Qt reports widget-relative coordinates from
/// `customContextMenuRequested`, Win32 reports logical client-area coordinates,
/// AppKit reports view-local points rounded to integers, and other backends
/// may omit them. Use `row` for portable context selection and treat `x`/`y`
/// only as hints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuContext {
    pub row: Option<usize>,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

/// When a context-menu item may appear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuWhen {
    #[default]
    Always,
    /// Only when the triggering context has a row.
    Row,
    /// Only when the triggering context has no row (empty area).
    Empty,
}

impl MenuWhen {
    pub fn matches(self, context: &MenuContext) -> bool {
        match self {
            Self::Always => true,
            Self::Row => context.row.is_some(),
            Self::Empty => context.row.is_none(),
        }
    }
}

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
    /// Context-menu visibility filter (`context="row"` / `context="empty"`).
    pub when: MenuWhen,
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
            when: MenuWhen::Always,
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
            when: MenuWhen::Always,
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

    pub fn when(mut self, when: MenuWhen) -> Self {
        self.when = when;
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

/// Filter a context menu tree for `context`, dropping hidden items and
/// collapsing separators so no leading, trailing or doubled separators remain.
pub fn filter_menu_items(items: &[MenuItem], context: &MenuContext) -> Vec<MenuItem> {
    let mut visible = Vec::new();
    let mut separator_pending = false;
    for item in items {
        if item.separator {
            if !visible.is_empty() {
                separator_pending = true;
            }
            continue;
        }
        if !item.when.matches(context) {
            continue;
        }
        let mut item = item.clone();
        if !item.children.is_empty() {
            item.children = filter_menu_items(&item.children, context);
            if item.children.is_empty() {
                continue;
            }
        }
        if separator_pending {
            visible.push(MenuItem::separator());
            separator_pending = false;
        }
        visible.push(item);
    }
    visible
}

impl Menu {
    /// The items visible for one context request.
    pub fn filtered_items(&self, context: &MenuContext) -> Vec<MenuItem> {
        filter_menu_items(&self.items, context)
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

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
/// Allocate one command-id slot per top-level menu item. Separators and
/// submenu placeholders carry sentinel `0`, keeping the slot list one-to-one
/// with the items passed to the native popup builder.
pub(crate) fn popup_command_ids(
    items: &[MenuItem],
    mut allocate: impl FnMut() -> u32,
) -> Vec<u32> {
    items
        .iter()
        .map(|item| {
            if item.separator || !item.children.is_empty() {
                0
            } else {
                allocate()
            }
        })
        .collect()
}

/// Map a native popup command id to its position in the top-level item slice.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn popup_command_index(command_ids: &[u32], selected: u32) -> Option<usize> {
    if selected == 0 {
        return None;
    }
    command_ids.iter().position(|&id| id == selected)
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

    fn labels(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| {
                if item.separator {
                    "---".to_string()
                } else {
                    item.label.clone()
                }
            })
            .collect()
    }

    #[test]
    fn context_menu_items_filter_by_row_and_collapse_separators() {
        let items = vec![
            MenuItem::separator(),
            MenuItem::new("Create", "create"),
            MenuItem::separator(),
            MenuItem::new("Delete", "delete").when(MenuWhen::Row),
            MenuItem::separator(),
            MenuItem::separator(),
            MenuItem::new("Create project", "create_project").when(MenuWhen::Empty),
            MenuItem::separator(),
            MenuItem::new("Always", "always"),
            MenuItem::separator(),
        ];
        let row = filter_menu_items(
            &items,
            &MenuContext {
                row: Some(2),
                x: Some(10),
                y: Some(20),
            },
        );
        assert_eq!(labels(&row), vec!["Create", "---", "Delete", "---", "Always"]);
        let empty = filter_menu_items(
            &items,
            &MenuContext {
                row: None,
                ..Default::default()
            },
        );
        assert_eq!(
            labels(&empty),
            vec!["Create", "---", "Create project", "---", "Always"]
        );
    }

    #[test]
    fn hidden_submenu_is_dropped_after_filtering() {
        let item = MenuItem::submenu(
            "More",
            vec![MenuItem::new("Only row", "row").when(MenuWhen::Row)],
        );
        let empty = MenuContext::default();
        assert!(filter_menu_items(&[item.clone()], &empty).is_empty());
        let row = filter_menu_items(
            &[item],
            &MenuContext {
                row: Some(0),
                ..Default::default()
            },
        );
        assert_eq!(row.len(), 1);
        assert_eq!(row[0].children.len(), 1);
        assert_eq!(row[0].children[0].label, "Only row");
    }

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

    #[test]
    fn win32_popup_command_index_keeps_separator_slots_aligned() {
        // [A, sep, B] allocates command ids for items and a 0 sentinel for the
        // separator, so selecting B maps back to item index 2, not 1.
        let items = vec![
            MenuItem::new("A", "a"),
            MenuItem::separator(),
            MenuItem::new("B", "b"),
        ];
        let mut next = 1000u32;
        let slots = popup_command_ids(&items, || {
            let id = next;
            next += 1;
            id
        });
        assert_eq!(slots, vec![1000, 0, 1001]);
        assert_eq!(popup_command_index(&slots, 1000), Some(0));
        assert_eq!(popup_command_index(&slots, 1001), Some(2));
        assert_eq!(popup_command_index(&slots, 0), None);
    }

}
