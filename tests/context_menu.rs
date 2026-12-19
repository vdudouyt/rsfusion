//! Generic context-menu definitions, attribute wiring, filtering and popup
//! selection dispatch.

use rsfusion::core::{Collection, Scalar, View};
use rsfusion::menu::{Menu, MenuContext, MenuItem, MenuWhen};
use rsfusion::ports::dummy::DummyBackend;
use rsfusion::decl::Declarative;
use rsfusion::runner::{dispatch_event_public, flush_view_public, IntoView};
use rsfusion::tree::{EltId, Event, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "context_menu.xml")]
struct MenuApp {
    rows: Collection<Vec<String>>,
    tree_rows: Collection<Vec<String>>,
    status: Scalar<String>,
    calls: Vec<(String, MenuContext)>,
}

impl MenuApp {
    fn create_session(&mut self, context: MenuContext) {
        self.calls.push(("create_session".into(), context));
        let next = self.rows.get().len();
        self.rows.push(vec![format!("created-{next}")]);
        self.status.set(format!("create_session row={:?}", context.row));
    }

    fn delete_session(&mut self, context: MenuContext) {
        self.calls.push(("delete_session".into(), context));
        self.status.set(format!("delete_session row={:?}", context.row));
    }

    fn create_project(&mut self, context: MenuContext) {
        self.calls.push(("create_project".into(), context));
        self.status.set(format!("create_project row={:?}", context.row));
    }

    fn row_right_clicked(&mut self, row: usize) {
        self.calls
            .push((format!("row_right_clicked:{row}"), MenuContext::default()));
    }

    fn handle_menu_action(&mut self, action: &str) {
        self.calls
            .push((format!("fallback:{action}"), MenuContext::default()));
    }
}

fn node_of(tree: &WidgetTree, kind: WidgetKind) -> rsfusion::tree::EltId {
    let nodes: Vec<_> = tree
        .all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == kind)
        .collect();
    assert_eq!(nodes.len(), 1, "expected one {kind:?}");
    nodes[0]
}

fn seeded_app() -> MenuApp {
    let mut app = MenuApp::default();
    app.rows.set(vec![vec!["row 0".into()], vec!["row 1".into()]]);
    app.tree_rows.set(vec![vec!["0".into(), "root".into()]]);
    app
}

fn labels(backend: &DummyBackend) -> Vec<String> {
    backend
        .last_context_menu_items()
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
fn context_menu_definitions_and_attributes_parse() {
    let mut view = IntoView::into_view(seeded_app());
    let tree = view.view();
    let table = node_of(&tree, WidgetKind::Table);
    let tree_node = node_of(&tree, WidgetKind::Tree);
    assert_eq!(tree.node(table).contextmenu.as_deref(), Some("session_menu"));
    assert_eq!(
        tree.node(tree_node).contextmenu.as_deref(),
        Some("project_menu")
    );

    let menus = View::menus(&view);
    assert_eq!(menus.len(), 2);
    assert_eq!(menus[0].id, "session_menu");
    let items = &menus[0].items;
    assert_eq!(items[0].label, "Create session");
    assert_eq!(items[1].separator, true);
    assert_eq!(items[2].when, MenuWhen::Row);
    assert_eq!(items[4].when, MenuWhen::Empty);
    assert_eq!(menus[1].id, "project_menu");
    assert_eq!(menus[1].items[0].label, "Create project");
}

#[test]
fn row_context_action_receives_row_and_flushes_models_and_bindings() {
    let mut view = IntoView::into_view(seeded_app());
    let mut tree = view.view();
    let table = node_of(&tree, WidgetKind::Table);
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    // One ContextMenuRequest drives both the existing onrowrightclick callback
    // and the selected context action with the same row/coordinates.
    backend.set_context_menu_response(Some(0));
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        table,
        Event::ContextMenuRequest {
            row: Some(1),
            x: Some(12),
            y: Some(34),
        },
    );
    assert_eq!(
        labels(&backend),
        vec!["Create session", "---", "Delete session", "---", "Always"]
    );
    let context = MenuContext {
        row: Some(1),
        x: Some(12),
        y: Some(34),
    };
    assert_eq!(
        view.state().calls,
        vec![
            ("row_right_clicked:1".to_string(), MenuContext::default()),
            ("create_session".to_string(), context),
        ]
    );
    assert_eq!(backend.context_menu_calls(), 1);
    assert_eq!(*view.state().status.get(), "create_session row=Some(1)");
    assert_eq!(view.state().rows.get().len(), 3);
    assert_eq!(
        tree.node(table).get_prop(PropKind::Rows),
        Some(&PropValue::Rows(vec![
            vec!["row 0".into()],
            vec!["row 1".into()],
            vec!["created-2".into()],
        ]))
    );
    let text = tree
        .all_nodes()
        .into_iter()
        .find(|id| tree.node(*id).kind == WidgetKind::Text)
        .unwrap();
    assert_eq!(
        tree.node(text).get_prop(PropKind::Text),
        Some(&PropValue::Text("create_session row=Some(1)".into()))
    );
}

#[test]
fn row_right_clicked_event_still_invokes_callback_without_opening_menu() {
    let mut view = IntoView::into_view(seeded_app());
    let mut tree = view.view();
    let table = node_of(&tree, WidgetKind::Table);
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    backend.set_context_menu_response(Some(0));
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        table,
        Event::RowRightClicked(1),
    );
    assert_eq!(
        view.state().calls,
        vec![("row_right_clicked:1".to_string(), MenuContext::default())]
    );
    assert_eq!(backend.context_menu_calls(), 0);
}

#[test]
fn empty_area_context_action_receives_none_and_filters_row_items() {
    let mut view = IntoView::into_view(seeded_app());
    let mut tree = view.view();
    let table = node_of(&tree, WidgetKind::Table);
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    backend.set_context_menu_response(Some(2)); // Create project
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        table,
        Event::ContextMenuRequest {
            row: None,
            x: Some(4),
            y: Some(5),
        },
    );
    assert_eq!(
        labels(&backend),
        vec!["Create session", "---", "Create project", "---", "Always"]
    );
    let context = MenuContext {
        row: None,
        x: Some(4),
        y: Some(5),
    };
    assert_eq!(
        view.state().calls,
        vec![("create_project".to_string(), context)]
    );
    assert_eq!(*view.state().status.get(), "create_project row=None");
}

#[test]
fn plain_context_action_falls_back_to_handle_menu_action() {
    let mut view = IntoView::into_view(seeded_app());
    let mut tree = view.view();
    let table = node_of(&tree, WidgetKind::Table);
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    backend.set_context_menu_response(Some(4)); // Always (plain fallback)
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        table,
        Event::ContextMenuRequest {
            row: None,
            x: None,
            y: None,
        },
    );
    assert_eq!(
        view.state().calls,
        vec![("fallback:always_action".to_string(), MenuContext::default())]
    );
}

#[test]
fn tree_context_menu_request_dispatches_through_the_same_path() {
    let mut view = IntoView::into_view(seeded_app());
    let mut tree = view.view();
    let tree_node = node_of(&tree, WidgetKind::Tree);
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    backend.set_context_menu_response(Some(0));
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        tree_node,
        Event::ContextMenuRequest {
            row: Some(0),
            x: None,
            y: None,
        },
    );
    assert_eq!(labels(&backend), vec!["Create project"]);
    assert_eq!(
        view.state().calls,
        vec![(
            "create_project".to_string(),
            MenuContext {
                row: Some(0),
                x: None,
                y: None
            }
        )]
    );
}


#[test]
fn legacy_rowmenu_alias_gets_same_row_and_coordinates_in_one_popup() {
    let context_calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let context_for_handler = std::rc::Rc::clone(&context_calls);
    let row_calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let row_for_build = std::rc::Rc::clone(&row_calls);
    let mut view = Declarative::new((), move |ui| {
        let row_for_handler = std::rc::Rc::clone(&row_for_build);
        ui.window().with(|ui| {
            ui.text()
                .text("legacy")
                .rowmenu("legacy_menu")
                .on_row_right_click(move |_state: &mut (), row| {
                    row_for_handler.borrow_mut().push(row);
                });
        });
    })
    .context_menu(Menu::new(
        "legacy_menu",
        vec![MenuItem::new("Open", "open")],
    ))
    .on_context_action("open", move |_state: &mut (), context| {
        context_for_handler.borrow_mut().push(context);
    });
    let mut tree = view.view();
    let node: EltId = tree
        .all_nodes()
        .into_iter()
        .find(|id| tree.node(*id).kind == WidgetKind::Text)
        .unwrap();
    assert_eq!(tree.node(node).contextmenu.as_deref(), Some("legacy_menu"));
    assert_eq!(tree.node(node).rowmenu.as_deref(), Some("legacy_menu"));
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    backend.set_context_menu_response(Some(0));
    let context = MenuContext {
        row: Some(4),
        x: Some(7),
        y: Some(9),
    };
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        node,
        Event::ContextMenuRequest {
            row: Some(4),
            x: Some(7),
            y: Some(9),
        },
    );
    assert_eq!(*row_calls.borrow(), vec![4]);
    assert_eq!(*context_calls.borrow(), vec![context]);
    assert_eq!(
        backend.context_menu_calls(),
        1,
        "legacy rowmenu must open exactly one popup"
    );
    assert_eq!(labels(&backend), vec!["Open"]);
}

#[derive(Default, View)]
#[view(path = "context_menu_remove.xml")]
struct RemoveApp {
    items: Collection<String>,
    rows: Collection<Vec<String>>,
    status: Scalar<String>,
    calls: Vec<String>,
}

impl RemoveApp {
    fn remove_all(&mut self, row: usize) {
        self.calls.push(format!("remove_all:{row}"));
        self.status.set("removed".into());
        self.items.clear();
    }

    fn open(&mut self, context: MenuContext) {
        self.calls.push(format!("open:{:?}", context.row));
    }
}

#[test]
fn callback_removing_widget_skips_stale_context_menu_without_panicking() {
    let mut app = RemoveApp::default();
    app.items.set(vec!["item".into()]);
    app.rows.set(vec![vec!["row".into()]]);
    let mut view = IntoView::into_view(app);
    let mut tree = view.view();
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);
    let table = node_of(&tree, WidgetKind::Table);

    backend.set_context_menu_response(Some(0));
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        table,
        Event::ContextMenuRequest {
            row: Some(0),
            x: Some(2),
            y: Some(3),
        },
    );

    assert!(!tree.contains(table), "row callback should remove the repeated table");
    assert_eq!(view.state().calls, vec!["remove_all:0"]);
    assert_eq!(
        backend.context_menu_calls(),
        0,
        "a removed widget must not open a stale menu"
    );
    assert_eq!(*view.state().status.get(), "removed");
}

#[derive(Default, View)]
#[view(path = "context_menu_panic.xml")]
struct PanicApp {
    calls: Vec<String>,
}

impl PanicApp {
    fn boom(&mut self, _context: MenuContext) {
        self.calls.push("boom".into());
        panic!("context action exploded");
    }
}

#[test]
fn context_action_panic_is_reported_through_msgbox() {
    let mut view = IntoView::into_view(PanicApp::default());
    let mut tree = view.view();
    let text = node_of(&tree, WidgetKind::Text);
    let mut backend = DummyBackend::new();
    flush_view_public(&mut view, &mut tree, &mut backend);

    backend.set_context_menu_response(Some(0));
    dispatch_event_public(
        &mut view,
        &mut tree,
        &mut backend,
        text,
        Event::ContextMenuRequest {
            row: None,
            x: None,
            y: None,
        },
    );

    assert_eq!(backend.context_menu_calls(), 1);
    let (kind, title, message) = backend
        .last_msgbox()
        .expect("panic should be reported through msgbox");
    assert_eq!(*kind, rsfusion::ports::MsgBoxKind::Error);
    assert_eq!(title, "Unhandled error");
    assert!(message.contains("context action exploded"), "{message}");
    assert_eq!(view.state().calls, vec!["boom"]);
}
