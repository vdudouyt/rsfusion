//! The view and tree currently driving the backend.
//!
//! A backend's event handler is `'static` and re-entrant: a widget callback can
//! open a modal dialog, whose nested event loop dispatches further events before
//! the outer callback returns. Reaching the live view and tree from that handler
//! therefore needs a shared, mutable, thread-local link back to `run` — the raw
//! pointers below.
//!
//! This is the one non-FFI use of `unsafe` in the crate, and it lives here so the
//! rest of `widgetlab` can be checked with `unsafe_code = "deny"` (see
//! `Cargo.toml`). Callers use [`with_active`] to borrow the live state for the
//! duration of a callback; only a dialog's save/restore path ever sees the raw
//! pointers, and it hands them straight back.

use crate::core::view::View;
use crate::tree::WidgetTree;
use std::cell::Cell;

/// The view a backend callback runs against. The `'static` bound is the same one
/// `run`/`dialog` require of their view type.
type ViewPtr = *mut (dyn View + 'static);

thread_local! {
    static ACTIVE_TREE: Cell<Option<*mut WidgetTree>> = const { Cell::new(None) };
    static ACTIVE_VIEW: Cell<Option<ViewPtr>> = const { Cell::new(None) };
}

/// Register the view/tree an event handler should act on.
pub fn set_active<V: View + 'static>(view: &mut V, tree: &mut WidgetTree) {
    ACTIVE_VIEW.with(|c| c.set(Some(view as *mut V as ViewPtr)));
    ACTIVE_TREE.with(|c| c.set(Some(tree as *mut WidgetTree)));
}

/// Put back a pair previously saved with [`active_tree_opt`]/[`active_view_opt`].
pub fn restore_active(tree: Option<*mut WidgetTree>, view: Option<ViewPtr>) {
    ACTIVE_TREE.with(|c| c.set(tree));
    ACTIVE_VIEW.with(|c| c.set(view));
}

/// The saved tree pointer, for a dialog that temporarily replaces it.
pub fn active_tree_opt() -> Option<*mut WidgetTree> {
    ACTIVE_TREE.with(|c| c.get())
}

/// The saved view pointer, for a dialog that temporarily replaces it.
pub fn active_view_opt() -> Option<ViewPtr> {
    ACTIVE_VIEW.with(|c| c.get())
}

/// Forget the active view/tree at the end of `run`.
pub fn clear_active() {
    ACTIVE_TREE.with(|c| c.set(None));
    ACTIVE_VIEW.with(|c| c.set(None));
}

/// Run `f` against the active view and tree.
///
/// # Re-entrancy
///
/// `f` may itself cause a nested event dispatch (a modal dialog driven from a
/// widget callback), and that dispatch re-enters this function. The shared
/// `&mut` references are exactly what lets the inner call run against the same
/// live state; callers must not hold onto them beyond the callback.
pub fn with_active<R>(f: impl FnOnce(&mut dyn View, &mut WidgetTree) -> R) -> R {
    let view = ACTIVE_VIEW.with(|c| c.get()).expect("no active view");
    let tree = ACTIVE_TREE.with(|c| c.get()).expect("no active tree");

    // SAFETY: `set_active` is the only writer and is called from `run` or a
    // dialog, both on this thread. The pointers are cleared once that scope
    // ends, and the references handed to `f` are never stored.
    unsafe { f(&mut *view, &mut *tree) }
}
