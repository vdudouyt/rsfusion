//! Caller-provided children of a compound widget are spliced at `<Children/>`.

use rsfusion::core::{Children, Scalar, View, Widget};
use rsfusion::runner::IntoView;
use rsfusion::tree::{EltId, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};

#[derive(Default, Widget)]
#[widget(path = "labeled.xml")]
struct Labeled {
    #[prop]
    title: Scalar<String>,
    #[children]
    children: Children,
}

impl Labeled {
    fn bump(&mut self) {}
}

#[derive(Default, View)]
#[view(path = "widget_main.xml")]
struct App {}

#[derive(Default, Widget)]
#[widget(path = "component_children_host.xml")]
struct SlotProbe {
    #[prop]
    title: Scalar<String>,
    #[children]
    children: Children,
}

impl SlotProbe {
    fn tail(&mut self) {}
}

#[derive(Default, View)]
#[view(path = "component_children_view.xml")]
struct MiddleApp {
    label: Scalar<String>,
}

fn text(tree: &WidgetTree, id: EltId) -> Option<String> {
    match tree.node(id).get_prop(PropKind::Text) {
        Some(PropValue::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn find_text(tree: &WidgetTree, wanted: &str) -> EltId {
    tree.all_nodes()
        .into_iter()
        .find(|id| {
            tree.node(*id).kind == WidgetKind::Text
                && text(tree, *id).as_deref() == Some(wanted)
        })
        .unwrap_or_else(|| panic!("no text node {wanted:?}"))
}

#[test]
fn caller_children_are_spliced_at_the_template_marker() {
    let mut view = IntoView::into_view(App::default());
    let tree = view.view();

    let first = find_text(&tree, "First");
    let bump = tree
        .all_nodes()
        .into_iter()
        .find(|id| {
            tree.node(*id).kind == WidgetKind::Button
                && tree.parent(*id) == tree.parent(first)
        })
        .expect("the bump button shares the template's VStack");
    let child = find_text(&tree, "Child A");

    let template_vstack = tree.parent(first).expect("the title has a parent");
    assert_eq!(tree.parent(bump), Some(template_vstack));
    assert_eq!(
        tree.parent(child),
        Some(template_vstack),
        "Child A must be a direct sibling of the template's own widgets"
    );
    assert_eq!(
        tree.children(template_vstack),
        vec![first, bump, child],
        "caller children must keep the <Children/> position"
    );
}

#[test]
fn caller_children_keep_the_marker_position_and_parent_bindings() {
    let mut view = IntoView::into_view(MiddleApp {
        label: Scalar::new("Parent".to_string()),
    });
    let tree = view.view();

    let title = find_text(&tree, "Probe");
    let parent_text = find_text(&tree, "Parent");
    let fixed = find_text(&tree, "Fixed");
    let tail = tree
        .all_nodes()
        .into_iter()
        .find(|id| {
            tree.node(*id).kind == WidgetKind::Button
                && tree.parent(*id) == tree.parent(title)
        })
        .expect("the tail button shares the template's VStack");

    let template_vstack = tree.parent(title).expect("the title has a parent");
    assert_eq!(
        tree.children(template_vstack),
        vec![title, parent_text, fixed, tail],
        "caller children must be inserted before the template's later Button"
    );
}
