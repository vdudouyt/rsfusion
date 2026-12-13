use rsfusion::*;
use rsfusion::tree::*;
use rsfusion::types::*;
use rsfusion::ports::dummy::DummyBackend;
use rsfusion::ports::{Backend, Services};
use std::cell::Cell;

#[test]
fn dummy_backend_receives_create_and_setprop() {
    let mut backend = DummyBackend::new();
    let mut tree = WidgetTree::new();

    let win = tree.add_node(WidgetKind::Window, None);
    let btn = tree.add_node(WidgetKind::Button, Some(win));
    tree.set_prop(btn, PropKind::Text, PropValue::Text("Click me".into()));

    backend.push_updates(tree.pull_updates());

    assert_eq!(backend.node_count(), 2);
    assert_eq!(backend.node_kind(win), Some(WidgetKind::Window));
    assert_eq!(backend.node_kind(btn), Some(WidgetKind::Button));
    assert_eq!(
        backend.prop_value(btn, PropKind::Text),
        Some(&PropValue::Text("Click me".into()))
    );
}

#[test]
fn dummy_backend_fire_event() {
    let mut backend = DummyBackend::new();
    let mut tree = WidgetTree::new();

    let btn = tree.add_node(WidgetKind::Button, None);
    let clicked = std::rc::Rc::new(Cell::new(false));
    let clicked2 = clicked.clone();
    tree.set_callback(btn, Box::new(move || clicked2.set(true)));

    backend.push_updates(tree.pull_updates());

    let tree = std::rc::Rc::new(std::cell::RefCell::new(tree));
    let tree_in_handler = std::rc::Rc::clone(&tree);
    backend.set_event_handler(move |_backend, id, event| {
        let tree = tree_in_handler.borrow();
        if let (Event::Clicked, Some(h)) = (event, tree.node(id).callback.as_deref()) {
            h();
        }
    });

    backend.fire_event(btn, Event::Clicked);
    assert!(clicked.get());
}

#[test]
fn dummy_backend_msgbox() {
    let mut backend = DummyBackend::new();
    backend.msgbox(MsgBoxKind::Error, "Test", "Error message");
}

#[test]
fn dummy_backend_clipboard_roundtrip() {
    let mut backend = DummyBackend::new();
    backend.set_clipboard_text("hello");
    assert_eq!(backend.get_clipboard_text(), Some("hello".to_string()));
}

#[test]
fn dummy_backend_prop_changed_roundtrip() {
    let mut backend = DummyBackend::new();
    let mut tree = WidgetTree::new();

    let field = tree.add_node(WidgetKind::TextField, None);
    tree.set_model_field(field, 0);
    tree.set_prop(field, PropKind::Text, PropValue::Text("initial".into()));

    backend.push_updates(tree.pull_updates());

    backend.fire_prop_changed(field, (PropKind::Text, PropValue::Text("user typed".into())));

    let updates = backend.pull_updates();
    assert_eq!(updates.len(), 1);
    match &updates[0] {
        OutboundUpdate::PropChanged { id, prop: (kind, value) } => {
            assert_eq!(*id, field);
            assert_eq!(*kind, PropKind::Text);
            assert_eq!(*value, PropValue::Text("user typed".into()));
        }
    }
}
