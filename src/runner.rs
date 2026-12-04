use crate::core::View;
use crate::ports::{Backend, Services, set_active_services, set_active_window, with_services};
use crate::tree::{EltId, Event, OutboundUpdate, WidgetTree};
use crate::types::{Bound, PropKind, PropValue};
use crate::core::view::View as ViewTrait;
use std::collections::HashSet;
use std::cell::Cell;

thread_local! {
    static ACTIVE_TREE: Cell<Option<*mut WidgetTree>> = const { Cell::new(None) };
    static ACTIVE_VIEW: Cell<Option<*mut dyn ViewTrait>> = const { Cell::new(None) };
}

fn active_view() -> *mut dyn ViewTrait {
    ACTIVE_VIEW.with(|c| c.get()).expect("no active view")
}

fn active_tree() -> *mut WidgetTree {
    ACTIVE_TREE.with(|c| c.get()).expect("no active tree")
}

// Public API for dialog support
pub fn active_tree_opt() -> Option<*mut WidgetTree> {
    ACTIVE_TREE.with(|c| c.get())
}

pub fn active_view_opt() -> Option<*mut dyn ViewTrait> {
    ACTIVE_VIEW.with(|c| c.get())
}

pub fn set_active(tree: *mut WidgetTree, view: *mut dyn ViewTrait) {
    ACTIVE_TREE.with(|c| c.set(Some(tree)));
    ACTIVE_VIEW.with(|c| c.set(Some(view)));
}

pub fn restore_active(tree: Option<*mut WidgetTree>, view: Option<*mut dyn ViewTrait>) {
    ACTIVE_TREE.with(|c| c.set(tree));
    ACTIVE_VIEW.with(|c| c.set(view));
}

pub fn run_update_pass_public(view: &mut dyn ViewTrait, tree: &mut WidgetTree) {
    run_update_pass(view, tree);
}

// Both parameters are `'static` because both are handed to the thread-locals below
// as raw trait-object pointers, and `*mut dyn Services` / `*mut dyn ViewTrait` mean
// `+ 'static`. Older rustc let `B` through without the bound; it was never sound.
pub fn run<V: View + 'static, B: Backend + 'static>(mut view: V, mut backend: B) {
    set_active_services(Some(&mut backend as *mut B as *mut dyn Services));
    set_active_window(backend.window_handle());

    let mut tree = view.view();

    if let Some(cfg) = view.window_config() {
        if let Some(root) = tree.root() {
            tree.set_prop(root, PropKind::Title, PropValue::Text(cfg.title.clone()));
            if cfg.width > 0 && cfg.height > 0 {
                tree.set_prop(root, PropKind::Geometry, PropValue::Rect(crate::types::Rect {
                    x: 0, y: 0, width: cfg.width, height: cfg.height,
                }));
            }
        }
    }

    // Evaluate bindings and conditions before the first paint, so a bound
    // title or label never shows as its raw `{{ … }}` template text.
    run_update_pass(&mut view, &mut tree);

    backend.push_updates(tree.pull_updates());

    // Redraw self-drawn widgets and push canvas commands
    redraw_self_drawn(&mut tree);
    backend.push_updates(tree.pull_updates());

    // Compute initial layout and push geometry to backend
    compute_and_push_layout(&mut view, &mut tree, &backend);
    backend.push_updates(tree.pull_updates());

    view.register_mpsc_wake(|| {
        with_services(|s| s.wake());
    });

    // Set active view/tree for the event handler
    let view_ptr: *mut V = &mut view;
    let tree_ptr: *mut WidgetTree = &mut tree;
    ACTIVE_VIEW.with(|c| c.set(Some(view_ptr as *mut dyn ViewTrait)));
    ACTIVE_TREE.with(|c| c.set(Some(tree_ptr)));

    // Set event handler BEFORE run_event_loop so dialog events work
    backend.set_event_handler(move |backend, id, event| {
        if matches!(event, Event::Tick) {
            let view = unsafe { &mut *active_view() };
            let tree = unsafe { &mut *active_tree() };
            if view.drain_messages() {
                // Through `flush_view`, not a bare update pass: a message may have
                // changed a bound `width=`, and a layout attribute only takes
                // effect once the layout runs again.
                flush_view(view, tree, backend);
            }
            return;
        }

        let is_right_click = matches!(event, Event::RowRightClicked(_));
        let view = unsafe { &mut *active_view() };
        let tree = unsafe { &mut *active_tree() };

        let result = crate::panic_guard::catch_handler(|| {
            handle_event(view, tree, id, event);
        });

        if let Err(e) = result {
            backend.msgbox(
                crate::ports::MsgBoxKind::Error,
                "Unhandled error",
                &e,
            );
        }

        // Drained before `flush_view`, not after: a write-back from here marks a
        // model field dirty, and the pass that pushes it is the one below.
        for update in backend.pull_updates() {
            apply_outbound(view, tree, update);
        }

        flush_view(view, tree, backend);

        // Check for rowmenu (context menu on right-click)
        if is_right_click {
            if let Some(rm) = tree.node(id).rowmenu.as_deref() {
                let menus = view.menus();
                for (i, menu) in menus.iter().enumerate() {
                    if menu.id == rm {
                        crate::menu::request_context_menu(i);
                        break;
                    }
                }
            }
        }

        // Check for pending context menu
        let pending_menu = crate::menu::take_pending_context_menu();
        if let Some(menu_idx) = pending_menu {
            let menus = view.menus();
            if let Some(menu) = menus.get(menu_idx) {
                let selected = backend.show_context_menu(&menu.items);
                if let Some(idx) = selected {
                    if let Some(action) = &menu.items[idx].action {
                        view.handle_menu_action(action);
                    }
                    run_update_pass(view, tree);
                    backend.push_updates(tree.pull_updates());
                }
            }
        }
    });

    // Wake the event loop so the first Tick drains pending mpsc messages
    backend.wake();

    // Install keyboard shortcuts
    let shortcuts = view.shortcuts();
    if !shortcuts.is_empty() {
        backend.install_shortcuts(&shortcuts);
    }

    // Put the window on screen, then lay out against the size it actually got,
    // then hand control to the view's `oninit` — which can now open a dialog
    // over a real window. Only then does the event loop start.
    backend.show_window();
    compute_and_push_layout(&mut view, &mut tree, &backend);
    backend.push_updates(tree.pull_updates());

    view.on_init();
    // `oninit` runs outside the event loop, so nothing else would push what it
    // changed — the populated table, say — to the backend.
    flush_view(&mut view, &mut tree, &mut backend);

    backend.run_event_loop();

    view.unregister_mpsc_wake();
    ACTIVE_VIEW.with(|c| c.set(None));
    ACTIVE_TREE.with(|c| c.set(None));
    set_active_services(None);
}

fn handle_event(view: &mut dyn ViewTrait, tree: &mut WidgetTree, id: EltId, event: Event) {
    match event {
        Event::Clicked => {
            clicked(view, tree, id);
        }
        Event::TextChanged(text) => {
            write_back(view, tree, id, PropKind::Text, PropValue::Text(text));
            // `onchange=` runs after the model has the new value.
            if let Some(h) = tree.node(id).change_callback.as_deref() {
                h();
            }
        }
        Event::SelectionChanged(sel) => {
            write_back(view, tree, id, PropKind::Selection, PropValue::Selection(sel));
        }
        Event::CheckToggled(checked) => {
            write_back(view, tree, id, PropKind::Checked, PropValue::Bool(checked));
        }
        Event::ValueChanged(val) => {
            write_back(view, tree, id, PropKind::Text, PropValue::Int(val));
        }
        Event::TabChanged(tab) => {
            write_back(view, tree, id, PropKind::Text, PropValue::Int(tab as i64));
        }
        Event::RowClicked(idx) => {
            if let Some(h) = tree.node(id).row_click_callback.as_deref() { h(idx); }
        }
        Event::RowDoubleClicked(idx) => {
            if let Some(h) = tree.node(id).row_dbl_click_callback.as_deref() { h(idx); }
        }
        Event::RowRightClicked(idx) => {
            if let Some(h) = tree.node(id).row_right_click_callback.as_deref() { h(idx); }
        }
        Event::HeaderClicked(col) => {
            if let Some(h) = tree.node(id).header_click_callback.as_deref() { h(col); }
        }
        Event::Tick => {}
        // Nothing to handle: every event re-runs the layout on the way out,
        // which is the whole point of a resize.
        Event::Resized => {}
        Event::Shortcut(action) => {
            view.handle_shortcut(&action);
        }
    }
}

/// Writes a user-driven widget change into the model field behind it — the
/// widget → model half of `model=`.
///
/// The value is also recorded on the node it came from, so the update pass that
/// follows recognises it as already delivered and does not push it straight back.
/// An echo costs nothing on paper, but Qt moves the caret to the end on every
/// `setText`, so it would jump the cursor in a field the user is still typing in.
/// Only the *originating* node is recorded: a sibling widget on the same model field
/// still gets the value, which is how a `<ProgressBar>` follows the `<Slider>` beside
/// it. (Not a `<SpinBox>`: its `#[model]` declares no message, so nothing pushes to
/// one at all — see the `#[model]` note in `crate::widgets`.)
///
/// The recording is skipped unless the change travels under the same message the
/// model pushes, or it would describe the node's state wrongly — a `<ListBox>`
/// reports a `Selection` while its model carries `Options`.
///
/// That mismatch is also why a `Selection` looks for its own field first. Rows and
/// selected-rows are separate values of separate shapes, so an element that names
/// both sends each to the field it belongs in; `apply_to_scalar` would drop a
/// `Selection` aimed at a row model rather than clobber it, and the selection would
/// go nowhere. Falling back to `model_field` keeps a `<ListBox model="…">` that
/// names no `selection=` reporting into its model as before.
fn write_back(
    view: &mut dyn ViewTrait,
    tree: &mut WidgetTree,
    id: EltId,
    kind: PropKind,
    value: PropValue,
) {
    let node = tree.node(id);
    let target = match kind {
        PropKind::Selection => node.selection_field.or(node.model_field),
        _ => node.model_field,
    };
    let Some(field) = target else {
        return;
    };
    if tree.node(id).model_prop == Some(kind) {
        tree.note_prop(id, kind, value.clone());
    }
    view.apply_prop_change(field, (kind, value));
}

/// A click: the model half of a radio group, then the element's own `onclick=`.
///
/// A radio reports a bare click — which alternative it stands for lives on the node,
/// not in the event — so selecting it means writing that alternative into the model.
/// Everything else follows from the update pass: each button sharing the field
/// re-derives whether it is the chosen one, so the rest deselect themselves. That is
/// why the backend leaves Qt's `autoExclusive` off; native grouping would collect
/// every radio under the one parent window into a single group.
fn clicked(view: &mut dyn ViewTrait, tree: &mut WidgetTree, id: EltId) {
    if let (Some(chosen), Some(field)) = (
        tree.node(id).model_value.clone(),
        tree.node(id).model_field,
    ) {
        // Qt has already toggled the button, and with `autoExclusive` off that can mean
        // it toggled *off* — re-clicking the selected one. Record what it now shows, so
        // the pass below sees a difference and re-asserts, rather than reading the
        // unchanged model as "nothing to do" and leaving the group with none selected.
        let was_checked = matches!(
            tree.node(id).get_prop(PropKind::Checked),
            Some(PropValue::Bool(true))
        );
        tree.note_prop(id, PropKind::Checked, PropValue::Bool(!was_checked));
        // `Text`, never `Bool`: `FromPropValue for String` accepts a bool and would
        // turn the group's selection into the literal string "true".
        view.apply_prop_change(field, (PropKind::Checked, PropValue::Text(chosen)));
    }
    if let Some(h) = tree.node(id).callback.as_deref() {
        h();
    }
}

/// [`clicked`] for tests, alongside [`write_back_public`].
pub fn click_public(view: &mut dyn ViewTrait, tree: &mut WidgetTree, id: EltId) {
    clicked(view, tree, id);
}

/// [`write_back`] for tests. `handle_event` is private and driven only from the
/// backend's event handler, so without this there is no seam for the widget → model
/// direction at all.
pub fn write_back_public(
    view: &mut dyn ViewTrait,
    tree: &mut WidgetTree,
    id: EltId,
    kind: PropKind,
    value: PropValue,
) {
    write_back(view, tree, id, kind, value);
}

fn run_update_pass(view: &mut dyn ViewTrait, tree: &mut WidgetTree) {
    let dirty = view.dirty_fields();
    if dirty.is_empty() {
        view.sync_collections(tree);
        return;
    }

    let dirty_set: HashSet<usize> = dirty.iter().copied().collect();

    // Re-evaluate conditions (if= visibility)
    let cond_updates: Vec<(EltId, bool)> = {
        tree.conditions()
            .into_iter()
            .filter(|(_, c)| c.deps.iter().any(|d| dirty_set.contains(d)))
            .map(|(id, c)| (id, view.eval_condition(c.id)))
            .collect()
    };
    for (id, visible) in cond_updates {
        tree.set_prop(id, PropKind::Visible, PropValue::Bool(visible));
    }

    // Re-evaluate `{{ … }}` bindings
    let updates: Vec<(EltId, Bound)> = {
        tree.bindings_with_deps()
            .into_iter()
            // A binding with no deps is constant, so nothing will ever mark it
            // dirty: evaluating it every pass is what lets it land at all. The
            // repeat costs nothing, since `set_prop` drops an unchanged value.
            .filter(|(_, b)| b.deps.is_empty() || b.deps.iter().any(|d| dirty_set.contains(d)))
            .map(|(id, b)| (id, view.eval_binding(b.id)))
            .collect()
    };

    for (id, bound) in updates {
        tree.apply_bound(id, bound);
    }

    view.sync_collections(tree);
    view.clear_dirty();
}

fn apply_outbound(view: &mut dyn ViewTrait, tree: &mut WidgetTree, update: OutboundUpdate) {
    match update {
        OutboundUpdate::PropChanged { id, prop: (kind, value) } => {
            write_back(view, tree, id, kind, value);
        }
    }
}

/// The inset between a window's edge and its content — the view's declared
/// `margin=`, defaulting the way the derive macro does.
pub(crate) fn layout_margin(view: &mut dyn ViewTrait) -> i32 {
    view.window_config().map(|cfg| cfg.margin).unwrap_or(10)
}

/// The area a view's root is laid out in. Once a window is on screen its real
/// client size drives the layout, so the content follows a resize. Before that
/// (and for a dialog, which is sized before it is shown) the declared size
/// applies, grown to fit the content — a declared size smaller than the widgets
/// inside would clip them, and Qt likewise enforces a layout's minimum over a
/// `resize()` request.
///
/// A size nobody declared is the content's own, the way `QWidget::adjustSize`
/// takes a window to its `sizeHint`. `<MainWindow>` with no attributes at all
/// leaves `window_config()` at `None`, and that used to mean 800x600 — so a
/// window holding one row of widgets opened with most of itself empty, and
/// adding a `title=` (which does produce a config, with a width of zero) quietly
/// changed how the window was sized. Both arms hug the content now.
pub(crate) fn layout_area(
    view: &mut dyn ViewTrait,
    tree: &WidgetTree,
    root: EltId,
    backend: &dyn Services,
) -> (i32, i32) {
    if let Some((w, h)) = backend.content_size() {
        return (w, h);
    }
    let margin = layout_margin(view);
    let (nat_w, nat_h) = crate::layout::natural_size(tree, root, margin, backend);
    match view.window_config() {
        Some(cfg) => (cfg.width.max(nat_w), cfg.height.max(nat_h)),
        None => (nat_w, nat_h),
    }
}

fn compute_and_push_layout(view: &mut dyn ViewTrait, tree: &mut WidgetTree, backend: &dyn crate::ports::Services) {
    let Some(root) = tree.root() else { return };
    let (avail_w, avail_h) = layout_area(view, tree, root, backend);
    let margin = layout_margin(view);
    let rects = crate::layout::compute_layout(tree, root, avail_w, avail_h, margin, backend);
    for (id, rect) in rects {
        tree.set_prop(id, PropKind::Geometry, PropValue::Rect(rect));
    }
}

/// Send everything a callback changed to the backend: re-evaluate bindings,
/// redraw self-drawn widgets, create the natives, then lay out against them.
fn flush_view<B: Backend>(view: &mut dyn ViewTrait, tree: &mut WidgetTree, backend: &mut B) {
    run_update_pass(view, tree);
    redraw_self_drawn(tree);
    // Create/update natives first: layout measures them, and a widget that does
    // not exist yet can only be guessed at.
    backend.push_updates(tree.pull_updates());
    compute_and_push_layout_dyn(view, tree, backend);
    backend.push_updates(tree.pull_updates());
}

fn compute_and_push_layout_dyn<B: Backend>(view: &mut dyn ViewTrait, tree: &mut WidgetTree, backend: &B) {
    compute_and_push_layout(view, tree, backend as &dyn crate::ports::Services)
}

fn redraw_self_drawn(tree: &mut WidgetTree) {
    for id in tree.all_nodes() {
        let node = tree.node_mut(id);
        let (fixed_w, fixed_h) = (node.fixed_width, node.fixed_height);
        if let Some(ref mut sd) = node.self_drawn {
            // `width=`/`height=` are layout attributes, so a self-drawn widget sized
            // from the template draws onto a canvas of that size; `size()` supplies
            // the natural size when the template says nothing.
            let (w, h) = sd.size();
            let cw = fixed_w.unwrap_or(w).max(1);
            let ch = fixed_h.unwrap_or(h).max(1);
            let mut canvas = crate::canvas::Canvas::new(cw, ch);
            sd.draw(&mut canvas);
            let commands = std::mem::take(&mut canvas.commands);
            tree.set_prop(id, crate::types::PropKind::Canvas, crate::types::PropValue::Canvas(cw, ch, commands));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::dummy::DummyBackend;
    use crate::tree::WidgetKind;

    /// What `examples/greeter.rs` declares: a bare `<MainWindow>` around one row.
    /// No `title=` and no `width=` means the derive macro emits no
    /// `window_config()` at all, so this stub leaves the trait default in place.
    struct BareWindow;

    impl View for BareWindow {
        fn view(&mut self) -> WidgetTree {
            let mut tree = WidgetTree::new();
            let win = tree.add_node(WidgetKind::Window, None);
            let column = tree.add_node(WidgetKind::Container, Some(win));
            tree.set_tag(column, "VStack".to_string());
            let row = tree.add_node(WidgetKind::Container, Some(column));
            tree.set_tag(row, "HStack".to_string());
            tree.add_node(WidgetKind::TextField, Some(row));
            let button = tree.add_node(WidgetKind::Button, Some(row));
            tree.set_prop(button, PropKind::Text, PropValue::Text("Greet".into()));
            tree
        }
    }

    #[test]
    fn an_undeclared_window_size_is_the_content_size() {
        let mut view = BareWindow;
        let mut tree = view.view();
        let mut backend = DummyBackend::new();
        backend.push_updates(tree.pull_updates());
        let root = tree.root().unwrap();

        // DummyBackend's hints: TextField 120x24, Button "Greet" 55x28. The row is
        // 120 + 4 spacing + 55 across and 28 tall; the window adds the default
        // 10px margin on each side. Not 800x600.
        assert_eq!(layout_area(&mut view, &tree, root, &backend), (199, 48));
    }
}
