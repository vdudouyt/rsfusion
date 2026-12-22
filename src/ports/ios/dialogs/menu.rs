//! Context menu via `UIAlertController` action sheet.
//!
//! `UIAlertController` action sheets are flat: they have no separators, check
//! marks or nested submenus. Separators are therefore dropped, checked items
//! get a leading `✓ `, submenu parents are shown as disabled rows (their
//! children are not flattened because that would lose the original top-level
//! index contract), and leaf items with no action are disabled. Selected
//! indices always map back to the original `items` slice.

use std::cell::Cell;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::ClassType;
use objc2_ui_kit::{UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle};

use super::super::{support, IosBackend};
use crate::menu::MenuItem;

type ActionBlock = RcBlock<dyn Fn(NonNull<UIAlertAction>)>;

pub(super) fn show(backend: &mut IosBackend, items: &[MenuItem]) -> Option<usize> {
    let mut rows: Vec<(usize, String, bool)> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if item.separator {
            continue;
        }
        let has_action = item.action.as_deref().is_some_and(|name| !name.is_empty());
        let is_submenu = !item.children.is_empty();
        if item.label.is_empty() && !has_action && !is_submenu && item.checked.is_none() {
            continue;
        }
        let mut label = item.label.clone();
        if item.checked == Some(true) {
            label = format!("✓ {label}");
        }
        if is_submenu && !label.is_empty() {
            label.push_str(" ›");
        }
        let enabled = has_action && !is_submenu;
        rows.push((index, label, enabled));
    }
    if rows.is_empty() {
        return None;
    }

    let presenter = backend.top_presenter()?;
    let mtm = backend.mtm();
    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        None,
        None,
        UIAlertControllerStyle::ActionSheet,
        mtm,
    );
    super::common::anchor_popover(&alert, &presenter);

    let done = Rc::new(Cell::new(false));
    let chosen: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));
    let mut handlers: Vec<ActionBlock> = Vec::with_capacity(rows.len() + 1);
    for (index, label, enabled) in rows {
        if !enabled {
            let action = UIAlertAction::actionWithTitle_style_handler(
                Some(&support::ns_string(&label)),
                UIAlertActionStyle::Default,
                None,
                mtm,
            );
            action.setEnabled(false);
            alert.addAction(&action);
            continue;
        }
        let chosen_slot = Rc::clone(&chosen);
        let done_slot = Rc::clone(&done);
        let block: ActionBlock = RcBlock::new(move |_action: NonNull<UIAlertAction>| {
            let _ = crate::panic_guard::catch_handler(|| chosen_slot.set(Some(index)));
            done_slot.set(true);
        });
        let action = UIAlertAction::actionWithTitle_style_handler(
            Some(&support::ns_string(&label)),
            UIAlertActionStyle::Default,
            Some(&block),
            mtm,
        );
        alert.addAction(&action);
        handlers.push(block);
    }
    let done_slot = Rc::clone(&done);
    let cancel: ActionBlock = RcBlock::new(move |_action: NonNull<UIAlertAction>| {
        let _ = crate::panic_guard::catch_handler(|| {});
        done_slot.set(true);
    });
    let cancel_action = UIAlertAction::actionWithTitle_style_handler(
        Some(&support::ns_string("Cancel")),
        UIAlertActionStyle::Cancel,
        Some(&cancel),
        mtm,
    );
    alert.addAction(&cancel_action);
    handlers.push(cancel);

    presenter.presentViewController_animated_completion(alert.as_super(), true, None);
    super::common::spin_until(&done);
    super::common::dismiss_controller(alert.as_super(), &presenter);
    let picked = chosen.get();
    drop(handlers);
    picked
}
