//! Widget-scoped shortcuts: registration on tree nodes, controller dispatch,
//! builder API, and cleanup when a repeated widget is destroyed.

use rsfusion::core::{Collection, Scalar, View};
use rsfusion::decl::{Component, Declarative, Ui};
use rsfusion::ports::dummy::DummyBackend;
use rsfusion::runner::{dispatch_event_public, flush_view_public, IntoView};
use rsfusion::shortcut::{Key, Modifiers};
use rsfusion::tree::{EltId, Event, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "widget_shortcuts.xml")]
struct ShortcutApp {
    composer: Scalar<String>,
    other: Scalar<String>,
    status: Scalar<String>,
    calls: Vec<String>,
}

impl ShortcutApp {
    fn send(&mut self) {
        self.calls.push("send".into());
        self.status.set("sent".into());
        self.composer.set(String::new());
    }

    fn cancel(&mut self) {
        self.calls.push("cancel".into());
        self.status.set("cancelled".into());
    }
}

fn node_of(tree: &WidgetTree, kind: WidgetKind) -> Vec<EltId> {
    tree.all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == kind)
        .collect()
}

#[test]
fn nested_shortcut_registers_on_target_node_and_dispatches_controller_method() {
    let mut app = ShortcutApp::default();
    app.composer.set("draft".into());
    let mut view = IntoView::into_view(app);
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    let areas = node_of(&tree, WidgetKind::TextArea);
    assert_eq!(areas.len(), 1);
    let area = areas[0];
    let fields = node_of(&tree, WidgetKind::TextField);
    assert_eq!(fields.len(), 1);
    let field = fields[0];

    // Widget shortcuts are per-node and are not added to the window list.
    assert!(View::shortcuts(&view).is_empty());
    let bindings = tree.widget_shortcuts(area);
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].key, Key::Enter);
    assert_eq!(bindings[0].mods, Modifiers::default());
    assert_eq!(bindings[0].action.as_deref(), Some("send"));
    assert_eq!(tree.widget_shortcuts(field)[0].key, Key::Escape);
    assert_eq!(tree.widget_shortcuts(field)[0].mods, Modifiers::parse("Ctrl"));
    assert_eq!(tree.widget_shortcuts(field)[0].action.as_deref(), Some("cancel"));

    // The backend receives the per-node bindings through InboundUpdate.
    assert_eq!(backend.widget_shortcuts(area).unwrap().len(), 1);
    assert_eq!(backend.widget_shortcuts(field).unwrap()[0].action.as_deref(), Some("cancel"));

    // Dispatching the shortcut action runs the controller method registered by
    // the nested Shortcut and flushes bound state.
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        area,
        Event::Shortcut("send".into()),
    );
    assert_eq!(view.state().calls, vec!["send"]);
    assert_eq!(*view.state().composer.get(), "");
    assert_eq!(view.state().status.get().as_str(), "sent");
    assert_eq!(
        tree.node(area).get_prop(PropKind::Text),
        Some(&PropValue::Text(String::new()))
    );

    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        field,
        Event::Shortcut("cancel".into()),
    );
    assert_eq!(view.state().calls, vec!["send", "cancel"]);
    assert_eq!(view.state().status.get().as_str(), "cancelled");
}

#[test]
fn programmatic_widget_shortcut_builder_uses_shared_dispatch() {
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let calls_for_build = std::rc::Rc::clone(&calls);
    let mut view = Declarative::new((), move |ui| {
        let calls_for_handler = std::rc::Rc::clone(&calls_for_build);
        ui.window().with(|ui| {
            ui.text_area().widget_shortcut(
                "Enter",
                "",
                "#send",
                move |_state: &mut ()| calls_for_handler.borrow_mut().push("send".to_string()),
            );
        });
    });
    let mut tree = view.view();
    let area = node_of(&tree, WidgetKind::TextArea)[0];
    let bindings = tree.widget_shortcuts(area);
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].key, Key::Enter);
    assert_eq!(bindings[0].action.as_deref(), Some("send"));
    assert!(tree.has_widget_shortcut_handler(area, "send"));

    let mut backend = DummyBackend::new();
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        area,
        Event::Shortcut("send".into()),
    );
    assert_eq!(*calls.borrow(), vec!["send".to_string()]);
}

#[derive(Default, View)]
#[view(path = "widget_shortcuts_repeat.xml")]
struct RepeatShortcutApp {
    items: Collection<String>,
    calls: Vec<String>,
}

impl RepeatShortcutApp {
    fn hit(&mut self) {
        self.calls.push("hit".into());
    }
}

#[test]
fn destroyed_repeated_widgets_remove_widget_shortcut_bindings() {
    let mut app = RepeatShortcutApp::default();
    app.items.set(vec!["one".into(), "two".into()]);
    let mut view = IntoView::into_view(app);
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    let old_areas = node_of(&tree, WidgetKind::TextArea);
    assert_eq!(old_areas.len(), 2);
    for id in &old_areas {
        assert_eq!(tree.widget_shortcuts(*id).len(), 1);
        assert_eq!(backend.widget_shortcuts(*id).unwrap().len(), 1);
    }

    view.state_mut().items.clear();
    flush_view_public(&mut view, &mut tree, &mut backend);

    assert!(node_of(&tree, WidgetKind::TextArea).is_empty());
    for id in &old_areas {
        assert!(tree.widget_shortcuts(*id).is_empty());
        assert!(
            backend.widget_shortcuts(*id).is_none(),
            "backend must remove shortcut hooks when the node is destroyed"
        );
    }
    // Window-level dispatch is separate: the removed nodes' handlers are gone,
    // and stale target dispatch cannot reach them.
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        old_areas[0],
        Event::Shortcut("hit".into()),
    );
    assert!(view.state().calls.is_empty());
}


#[test]
fn two_widgets_with_same_action_use_their_own_handlers_and_clean_up() {
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let build_calls = std::rc::Rc::clone(&calls);
    let mut view = Declarative::new((), move |ui| {
        let first = std::rc::Rc::clone(&build_calls);
        let second = std::rc::Rc::clone(&build_calls);
        ui.window().with(|ui| {
            ui.text_area().widget_shortcut(
                "Enter",
                "",
                "#ping",
                move |_state: &mut ()| first.borrow_mut().push("first".to_string()),
            );
            ui.text_area().widget_shortcut(
                "Enter",
                "",
                "#ping",
                move |_state: &mut ()| second.borrow_mut().push("second".to_string()),
            );
        });
    });
    let mut tree = view.view();
    let areas = node_of(&tree, WidgetKind::TextArea);
    assert_eq!(areas.len(), 2);
    let mut backend = DummyBackend::new();

    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        areas[0],
        Event::Shortcut("ping".into()),
    );
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        areas[1],
        Event::Shortcut("ping".into()),
    );
    assert_eq!(*calls.borrow(), vec!["first".to_string(), "second".to_string()]);

    tree.remove_subtree(areas[0]);
    assert!(!tree.has_widget_shortcut_handler(areas[0], "ping"));
    assert!(tree.has_widget_shortcut_handler(areas[1], "ping"));
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        areas[0],
        Event::Shortcut("ping".into()),
    );
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        areas[1],
        Event::Shortcut("ping".into()),
    );
    assert_eq!(
        *calls.borrow(),
        vec!["first".to_string(), "second".to_string(), "second".to_string()]
    );
}

struct ShortcutComponent {
    name: &'static str,
    log: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl Component for ShortcutComponent {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_area().widget_shortcut(
            "Enter",
            "",
            "#same_name",
            |component: &mut Self| {
                component
                    .log
                    .borrow_mut()
                    .push(component.name.to_string());
            },
        );
    }
}

#[test]
fn repeated_component_instances_route_same_action_independently() {
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log_for_build = std::rc::Rc::clone(&log);
    let mut view = Declarative::new((), move |ui| {
        let log = std::rc::Rc::clone(&log_for_build);
        ui.window().with(|ui| {
            ui.vstack().with(|ui| {
                ui.component(ShortcutComponent {
                    name: "left",
                    log: std::rc::Rc::clone(&log),
                });
                ui.component(ShortcutComponent {
                    name: "right",
                    log: std::rc::Rc::clone(&log),
                });
            });
        });
    });
    let mut tree = view.view();
    let areas = node_of(&tree, WidgetKind::TextArea);
    assert_eq!(areas.len(), 2);
    let mut backend = DummyBackend::new();

    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        areas[0],
        Event::Shortcut("same_name".into()),
    );
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        areas[1],
        Event::Shortcut("same_name".into()),
    );
    assert_eq!(*log.borrow(), vec!["left".to_string(), "right".to_string()]);
}

#[test]
fn root_and_widget_shortcuts_with_same_action_stay_separate() {
    let root_calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let widget_calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let root_for_handler = std::rc::Rc::clone(&root_calls);
    let widget_for_build = std::rc::Rc::clone(&widget_calls);
    let mut view = Declarative::new((), move |ui| {
        let widget_for_handler = std::rc::Rc::clone(&widget_for_build);
        ui.window().with(|ui| {
            ui.text_area().widget_shortcut(
                "Enter",
                "",
                "#shared",
                move |_state: &mut ()| {
                    widget_for_handler.borrow_mut().push("widget".to_string());
                },
            );
        });
    })
    .shortcut("Enter", "", "#shared", move |_state: &mut ()| {
        root_for_handler.borrow_mut().push("root".to_string());
    });
    let mut tree = view.view();
    let root = tree.root().unwrap();
    let area = node_of(&tree, WidgetKind::TextArea)[0];
    let mut backend = DummyBackend::new();

    assert_eq!(View::shortcuts(&view).len(), 1);
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        root,
        Event::Shortcut("shared".into()),
    );
    assert_eq!(*root_calls.borrow(), vec!["root".to_string()]);
    assert!(widget_calls.borrow().is_empty());

    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        area,
        Event::Shortcut("shared".into()),
    );
    assert_eq!(*root_calls.borrow(), vec!["root".to_string()]);
    assert_eq!(*widget_calls.borrow(), vec!["widget".to_string()]);

    // A stale widget event after node teardown must not fall back into the
    // root/window action registry even when both use the same action name.
    tree.remove_subtree(area);
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        area,
        Event::Shortcut("shared".into()),
    );
    assert_eq!(*root_calls.borrow(), vec!["root".to_string()]);
    assert_eq!(*widget_calls.borrow(), vec!["widget".to_string()]);
}

#[test]
fn root_shortcut_event_from_another_tree_still_dispatches_active_view_root() {
    // Win32 installs one accelerator table and may report a dialog's window
    // shortcut against the main tree's root id while the dialog tree is active.
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let calls_for_handler = std::rc::Rc::clone(&calls);
    let mut view = Declarative::new((), |_ui| {}).shortcut(
        "Escape",
        "",
        "#close",
        move |_state: &mut ()| calls_for_handler.borrow_mut().push("close".to_string()),
    );
    let mut tree = view.view();
    let mut other_tree = WidgetTree::new();
    let foreign_root = other_tree.add_node(WidgetKind::Window, None);
    let mut backend = DummyBackend::new();
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        foreign_root,
        Event::Shortcut("close".into()),
    );
    assert_eq!(*calls.borrow(), vec!["close".to_string()]);
}


#[test]
fn programmatic_builders_reject_invalid_modifiers() {
    for bad in ["Ctlr", "Ctrl|Bogus", "Ctrl|", "Ctrl||Alt"] {
        let root_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _view = Declarative::new((), |_ui| {}).shortcut(
                "Enter",
                bad,
                "#send",
                |_state: &mut ()| {},
            );
        }))
        .unwrap_err();
        let message = root_panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| root_panic.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(
            message.contains("shortcut modifier") || message.contains("empty shortcut modifier"),
            "unexpected root builder error for {bad:?}: {message}"
        );

        let bad_owned = bad.to_string();
        let widget_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let mut view = Declarative::new((), move |ui| {
                ui.window().with(|ui| {
                    ui.text_area().widget_shortcut(
                        "Enter",
                        &bad_owned,
                        "#send",
                        |_state: &mut ()| {},
                    );
                });
            });
            let _tree = view.view();
        }))
        .unwrap_err();
        let message = widget_panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| widget_panic.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(
            message.contains("shortcut modifier") || message.contains("empty shortcut modifier"),
            "unexpected widget builder error for {bad:?}: {message}"
        );
    }
}
