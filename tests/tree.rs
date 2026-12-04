use widgetlab::tree::*;
use widgetlab::types::{Policy, *};

#[test]
fn tree_add_node_produces_create() {
    let mut tree = WidgetTree::new();
    let id = tree.add_node(WidgetKind::Window, None);
    let updates = tree.pull_updates();
    assert_eq!(updates.len(), 1);
    match &updates[0] {
        InboundUpdate::Create { id: eid, parent, kind } => {
            assert_eq!(*eid, id);
            assert!(parent.is_none());
            assert_eq!(*kind, WidgetKind::Window);
        }
        _ => panic!("expected Create"),
    }
}

#[test]
fn tree_add_child_sets_parent() {
    let mut tree = WidgetTree::new();
    let root = tree.add_node(WidgetKind::Window, None);
    let child = tree.add_node(WidgetKind::Button, Some(root));
    assert_eq!(tree.parent(child), Some(root));
    assert_eq!(tree.children(root), vec![child]);
}

#[test]
fn tree_set_prop_produces_update() {
    let mut tree = WidgetTree::new();
    let id = tree.add_node(WidgetKind::Text, None);
    tree.pull_updates();

    tree.set_prop(id, PropKind::Text, PropValue::Text("hello".into()));
    let updates = tree.pull_updates();
    assert_eq!(updates.len(), 1);
    match &updates[0] {
        InboundUpdate::SetProp { id: eid, prop: (kind, value) } => {
            assert_eq!(*eid, id);
            assert_eq!(*kind, PropKind::Text);
            assert_eq!(*value, PropValue::Text("hello".into()));
        }
        _ => panic!("expected SetProp"),
    }
}

#[test]
fn tree_set_prop_same_value_no_update() {
    let mut tree = WidgetTree::new();
    let id = tree.add_node(WidgetKind::Text, None);
    tree.set_prop(id, PropKind::Text, PropValue::Text("hello".into()));
    tree.pull_updates();

    tree.set_prop(id, PropKind::Text, PropValue::Text("hello".into()));
    let updates = tree.pull_updates();
    assert!(updates.is_empty());
}

#[test]
fn tree_set_prop_different_value_updates() {
    let mut tree = WidgetTree::new();
    let id = tree.add_node(WidgetKind::Text, None);
    tree.set_prop(id, PropKind::Text, PropValue::Text("hello".into()));
    tree.pull_updates();

    tree.set_prop(id, PropKind::Text, PropValue::Text("world".into()));
    let updates = tree.pull_updates();
    assert_eq!(updates.len(), 1);
}

#[test]
fn tree_pull_updates_drains() {
    let mut tree = WidgetTree::new();
    tree.add_node(WidgetKind::Window, None);
    let first = tree.pull_updates();
    assert!(!first.is_empty());
    let second = tree.pull_updates();
    assert!(second.is_empty());
}

#[test]
fn tree_root_tracking() {
    let mut tree = WidgetTree::new();
    assert!(tree.root().is_none());
    let root = tree.add_node(WidgetKind::Window, None);
    assert_eq!(tree.root(), Some(root));
    let child = tree.add_node(WidgetKind::Button, Some(root));
    assert_eq!(tree.root(), Some(root));
    assert_ne!(tree.root(), Some(child));
}

#[test]
fn tree_bindings() {
    let mut tree = WidgetTree::new();
    let id = tree.add_node(WidgetKind::Text, None);
    tree.add_binding(id, BindingInfo { id: 0, deps: vec![0, 1] });
    tree.add_binding(id, BindingInfo { id: 1, deps: vec![2] });
    let bindings = tree.bindings_with_deps();
    assert_eq!(bindings.len(), 2);
    assert!(bindings.iter().all(|(elt, _)| *elt == id));
    assert_eq!(bindings[0].1.deps, vec![0, 1]);
    assert_eq!(bindings[1].1.deps, vec![2]);
}

#[test]
fn tree_size_policy_default() {
    let mut tree = WidgetTree::new();
    let btn = tree.add_node(WidgetKind::Button, None);
    assert_eq!(tree.node(btn).hor_policy, Policy::Minimum);
    let field = tree.add_node(WidgetKind::TextField, None);
    assert_eq!(tree.node(field).hor_policy, Policy::Expanding);
}

#[test]
fn tree_set_size_policy() {
    let mut tree = WidgetTree::new();
    let btn = tree.add_node(WidgetKind::Button, None);
    tree.set_size_policy(btn, Policy::Expanding, Policy::Minimum);
    assert_eq!(tree.node(btn).hor_policy, Policy::Expanding);
    assert_eq!(tree.node(btn).vert_policy, Policy::Minimum);
}
