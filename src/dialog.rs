use crate::ports::{current_window_handle as backend_window_handle, with_services};
use crate::types::{PropKind, PropValue, WindowHandle};
use crate::core::View;
use crate::runner::IntoView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogOutcome {
    Pending,
    Accept,
    Cancel,
}

thread_local! {
    static DIALOG_OUTCOME_STACK: std::cell::RefCell<Vec<DialogOutcome>> = std::cell::RefCell::new(Vec::new());
}

pub fn dialog_accept() {
    DIALOG_OUTCOME_STACK.with(|s| {
        if let Some(top) = s.borrow_mut().last_mut() {
            *top = DialogOutcome::Accept;
        }
    });
    with_services(|s| s.end_modal(true));
}

pub fn dialog_cancel() {
    DIALOG_OUTCOME_STACK.with(|s| {
        if let Some(top) = s.borrow_mut().last_mut() {
            *top = DialogOutcome::Cancel;
        }
    });
    with_services(|s| s.end_modal(false));
}

pub fn current_outcome() -> DialogOutcome {
    DIALOG_OUTCOME_STACK.with(|s| {
        s.borrow()
            .last()
            .copied()
            .unwrap_or(DialogOutcome::Pending)
    })
}

/// Show `view` as a modal dialog over the current window and run it to
/// completion. Returns the view back — carrying whatever the user typed into
/// it — when accepted, `None` when cancelled.
pub fn dialog<V: View + 'static>(mut view: V) -> Option<V> {
    // The parent's backend is still active, so this is the same point in the
    // lifetime as `runner::run_with`'s prepare call.
    view.prepare();
    let mut tree = view.view();

    // Save current active tree/view
    let saved_tree = crate::ports::active::active_tree_opt();
    let saved_view = crate::ports::active::active_view_opt();

    // Set dialog's tree/view as active
    crate::ports::active::set_active(&mut view, &mut tree);

    // Title the window from the view's config, as `runner::run_with` does for the
    // main window.
    let root = tree.root();
    if let (Some(root), Some(cfg)) = (root, view.window_config()) {
        tree.set_prop(root, PropKind::Title, PropValue::Text(cfg.title.clone()));
    }
    // Evaluate bindings and conditions once before anything is shown, so a
    // bound title (`title="{{ … }}"`) and any `if=` come up resolved rather
    // than as their raw template text.
    crate::runner::run_update_pass_public(&mut view, &mut tree);

    // Push dialog updates (create native widgets — still unshown)
    with_services(|s| s.push_updates(tree.pull_updates()));

    // Size the dialog, lay its children out inside it, and push both. All of
    // this has to land before the window is shown, so it comes up complete.
    if let Some(root) = root {
        let margin = crate::runner::layout_margin(&mut view);
        let (w, h) = with_services(|s| crate::runner::layout_area(&mut view, &tree, root, s));
        tree.set_prop(root, PropKind::Geometry, PropValue::Rect(crate::types::Rect {
            x: 0, y: 0, width: w, height: h,
        }));
        let rects = with_services(|s| crate::layout::compute_layout(&tree, root, w, h, margin, s));
        for (id, rect) in rects {
            tree.set_prop(id, PropKind::Geometry, PropValue::Rect(rect));
        }
        with_services(|s| s.push_updates(tree.pull_updates()));
    }

    // Shortcuts belong to the dialog while it is the active window; Qt parents
    // them to the QDialog and deletes them with it.
    let shortcuts = view.shortcuts();
    if !shortcuts.is_empty() {
        if let Some(root) = root {
            with_services(|s| s.install_shortcuts(root, &shortcuts));
        }
    }

    // Push dialog outcome
    DIALOG_OUTCOME_STACK.with(|s| s.borrow_mut().push(DialogOutcome::Pending));

    // Show the dialog and run it modally. The backend owns the nested event
    // loop; `dialog_accept`/`dialog_cancel` end it from inside a widget
    // callback, and Esc / the window manager's close button end it as a reject.
    let accepted = match root {
        Some(root) => with_services(|s| s.exec_modal(root)),
        None => false,
    };

    let outcome = DIALOG_OUTCOME_STACK.with(|s| s.borrow_mut().pop()).unwrap_or(DialogOutcome::Cancel);
    // A dialog dismissed without a callback (Esc, close button) leaves the
    // outcome pending — the loop's result decides it.
    let outcome = match outcome {
        DialogOutcome::Pending if accepted => DialogOutcome::Accept,
        DialogOutcome::Pending => DialogOutcome::Cancel,
        settled => settled,
    };

    // Destroy dialog widgets
    let destroy_updates: Vec<_> = tree.all_nodes()
        .into_iter()
        .map(|id| crate::tree::InboundUpdate::Destroy { id })
        .collect();
    with_services(|s| s.push_updates(destroy_updates));

    // Restore active tree/view
    crate::ports::active::restore_active(saved_tree, saved_view);

    match outcome {
        DialogOutcome::Accept => Some(view),
        _ => None,
    }
}

/// Show a separate dialog view and return its controller state when accepted.
///
/// A dialog is its own `#[view(path = "…")]` type, usually rooted at `<Dialog>`;
/// call this from the Rust code that needs it:
///
/// ```ignore
/// if let Some(dialog) = rsfusion::run_dialog(NameDialog::default()) {
///     self.name.set(dialog.name.get().clone());
/// }
/// ```
pub fn run_dialog<V: IntoView + 'static>(view: V) -> Option<V::State> {
    let view = view.into_view();
    let accepted = dialog(view)?;
    V::take_state(accepted)
}

pub fn current_window_handle() -> WindowHandle {
    backend_window_handle()
}
