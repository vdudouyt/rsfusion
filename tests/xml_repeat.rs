//! The `rs-repeat="item in field"` XML directive.
//!
//! Each test builds a view, mutates the collection behind a repeat, and inspects
//! the resulting widget tree. The update-kind assertion keeps the directive
//! honest: repeating is middleware and must not invent a backend message.

use rsfusion::core::{Collection, Scalar, View, Widget};
use rsfusion::runner::IntoView;
use rsfusion::tree::{EltId, InboundUpdate, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};
use std::collections::HashSet;

fn text_values(tree: &WidgetTree) -> Vec<String> {
    let mut values: Vec<String> = tree
        .all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == WidgetKind::Text)
        .filter_map(|id| match tree.node(id).get_prop(PropKind::Text) {
            Some(PropValue::Text(text)) => Some(text.clone()),
            _ => None,
        })
        .collect();
    values.sort();
    values
}

fn text_ids(tree: &WidgetTree) -> HashSet<EltId> {
    tree.all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == WidgetKind::Text)
        .collect()
}

fn text_node(tree: &WidgetTree, value: &str) -> EltId {
    tree.all_nodes()
        .into_iter()
        .find(|id| {
            tree.node(*id).kind == WidgetKind::Text
                && matches!(
                    tree.node(*id).get_prop(PropKind::Text),
                    Some(PropValue::Text(text)) if text == value
                )
        })
        .unwrap_or_else(|| panic!("no text node {value:?}"))
}

fn ordered_text_values(tree: &WidgetTree) -> Vec<String> {
    let first = tree
        .all_nodes()
        .into_iter()
        .find(|id| tree.node(*id).kind == WidgetKind::Text)
        .expect("no text node");
    let container = tree.parent(first).expect("text node has no parent");
    tree.children(container)
        .into_iter()
        .filter_map(|id| match tree.node(id).get_prop(PropKind::Text) {
            Some(PropValue::Text(text)) if tree.node(id).kind == WidgetKind::Text => {
                Some(text.clone())
            }
            _ => None,
        })
        .collect()
}

fn repeat_updates(updates: &[InboundUpdate]) -> bool {
    updates.iter().any(|update| {
        matches!(
            update,
            InboundUpdate::Create { .. }
                | InboundUpdate::Destroy { .. }
                | InboundUpdate::SetProp { .. }
        )
    })
}

/// Repeating creates and destroys children; it must not emit a new update kind.
fn assert_only_existing_updates(updates: &[InboundUpdate]) {
    for update in updates {
        assert!(
            matches!(
                update,
                InboundUpdate::Create { .. }
                    | InboundUpdate::Destroy { .. }
                    | InboundUpdate::SetProp { .. }
            ),
            "repeat emitted a non-existent update kind: {update:?}"
        );
    }
    assert!(repeat_updates(updates), "the repeat did not touch the tree");
}

#[derive(Default, View)]
#[view(path = "repeat_collection.xml")]
struct CollectionList {
    items: Collection<String>,
}

#[derive(Default, View)]
#[view(path = "repeat_scalar.xml")]
struct ScalarList {
    items: Scalar<Vec<String>>,
}

#[derive(Default, View)]
#[view(path = "repeat_nested.xml")]
struct NestedLists {
    rows: Collection<String>,
    cols: Collection<String>,
}

struct Person {
    full_name: String,
}

#[derive(View)]
#[view(path = "repeat_person.xml")]
struct PersonList {
    people: Collection<Person>,
}

#[derive(Default, Widget)]
#[widget(path = "repeat_component.xml")]
struct TagList {
    #[prop]
    title: Scalar<String>,
    items: Collection<String>,
}

impl TagList {
    fn add(&mut self) {
        self.items.push("new".into());
    }
}

#[derive(Default, View)]
#[view(path = "repeat_component_view.xml")]
struct TagListHost {}

#[derive(Default, Widget)]
#[widget(path = "repeat_labeled.xml")]
struct Labeled {
    #[prop]
    title: Scalar<String>,
}

#[derive(Default, View)]
#[view(path = "repeat_compound_view.xml")]
struct CompoundList {
    items: Collection<String>,
}

#[test]
fn a_collection_renders_once_per_item() {
    let state = CollectionList {
        items: Collection::new(vec!["a".into(), "b".into()]),
    };
    let mut view = IntoView::into_view(state);
    let tree = view.view();

    assert_eq!(text_values(&tree), ["a", "b"]);
    let mut tooltips: Vec<String> = tree
        .all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == WidgetKind::Button)
        .filter_map(|id| match tree.node(id).get_prop(PropKind::Tooltip) {
            Some(PropValue::Text(text)) => Some(text.clone()),
            _ => None,
        })
        .collect();
    tooltips.sort();
    assert_eq!(tooltips, ["tip a", "tip b"]);
}

#[test]
fn a_collection_push_only_rebuilds_the_new_row() {
    let state = CollectionList {
        items: Collection::new(vec!["a".into(), "b".into()]),
    };
    let mut view = IntoView::into_view(state);
    let mut tree = view.view();
    tree.pull_updates();
    let before = text_ids(&tree);

    view.state_mut().items.push("c".into());
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();

    assert_only_existing_updates(&updates);
    assert!(
        !updates
            .iter()
            .any(|update| matches!(update, InboundUpdate::Destroy { .. })),
        "a push destroyed existing rows: {updates:?}"
    );
    assert!(
        updates.iter().any(|update| matches!(
            update,
            InboundUpdate::Create {
                kind: WidgetKind::Text,
                ..
            }
        )),
        "the new row was not created: {updates:?}"
    );

    let after = text_ids(&tree);
    assert!(
        before.is_subset(&after),
        "existing rows were replaced: before={before:?}, after={after:?}"
    );
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(text_values(&tree), ["a", "b", "c"]);
}

#[test]
fn collection_journal_updates_only_the_changed_rows() {
    let mut view = IntoView::into_view(CollectionList {
        items: Collection::new(vec!["a".into(), "b".into(), "c".into()]),
    });
    let mut tree = view.view();
    tree.pull_updates();
    let id_a = text_node(&tree, "a");
    let id_b = text_node(&tree, "b");
    let id_c = text_node(&tree, "c");
    let text_before = text_ids(&tree);

    view.state_mut().items.update(1, "B".into());
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    let destroyed_text: Vec<_> = updates
        .iter()
        .filter_map(|update| match update {
            InboundUpdate::Destroy { id } if text_before.contains(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(destroyed_text, vec![id_b]);
    assert_eq!(text_node(&tree, "a"), id_a);
    assert_eq!(text_node(&tree, "c"), id_c);
    assert_eq!(text_values(&tree), ["B", "a", "c"]);
    let id_b_new = text_node(&tree, "B");
    assert_ne!(id_b_new, id_b);

    let text_before = text_ids(&tree);
    view.state_mut().items.remove(0);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    let destroyed_text: Vec<_> = updates
        .iter()
        .filter_map(|update| match update {
            InboundUpdate::Destroy { id } if text_before.contains(id) => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(destroyed_text, vec![id_a]);
    assert_eq!(text_node(&tree, "B"), id_b_new);
    assert_eq!(text_node(&tree, "c"), id_c);
    assert_eq!(text_values(&tree), ["B", "c"]);

    view.state_mut().items.insert(1, "b".into());
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    assert!(
        !updates
            .iter()
            .any(|update| matches!(update, InboundUpdate::Destroy { .. })),
        "an insert destroyed existing rows: {updates:?}"
    );
    assert_eq!(ordered_text_values(&tree), ["B", "b", "c"]);
    assert_eq!(text_node(&tree, "B"), id_b_new);
    assert_eq!(text_node(&tree, "c"), id_c);
}

#[test]
fn compound_collection_deltas_resolve_shifted_indices() {
    let mut view = IntoView::into_view(CollectionList {
        items: Collection::new(vec!["a".into(), "b".into()]),
    });
    let mut tree = view.view();
    tree.pull_updates();

    // Initial -> [a,b]; push c, insert x at 0, update index 2 to B, remove
    // index 1: the final rows are [x,B,c].
    view.state_mut().items.push("c".into());
    view.state_mut().items.insert(0, "x".into());
    view.state_mut().items.update(2, "B".into());
    view.state_mut().items.remove(1);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);

    assert_eq!(ordered_text_values(&tree), ["x", "B", "c"]);
    assert_eq!(text_values(&tree), ["B", "c", "x"]);
}

#[test]
fn a_collection_reset_rebuilds_every_row() {
    let mut view = IntoView::into_view(CollectionList {
        items: Collection::new(vec!["a".into(), "b".into()]),
    });
    let mut tree = view.view();
    tree.pull_updates();
    let before = text_ids(&tree);

    view.state_mut().items.set(vec!["c".into(), "d".into()]);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();

    assert!(
        before
            .iter()
            .all(|id| updates.iter().any(|update| matches!(update, InboundUpdate::Destroy { id: gone } if gone == id))),
        "a reset did not destroy the old rows: {updates:?}"
    );
    let after = text_ids(&tree);
    assert!(after.is_disjoint(&before));
    assert_eq!(text_values(&tree), ["c", "d"]);
}

#[test]
fn a_scalar_vec_is_another_repeat_source() {
    let state = ScalarList {
        items: Scalar::new(vec!["one".into()]),
    };
    let mut view = IntoView::into_view(state);
    let mut tree = view.view();
    tree.pull_updates();
    assert_eq!(text_values(&tree), ["one"]);

    view.state_mut().items.set(vec!["one".into(), "two".into()]);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();

    assert_only_existing_updates(&updates);
    assert_eq!(text_values(&tree), ["one", "two"]);
}

#[test]
fn repeat_items_do_not_need_clone() {
    let mut people = Collection::new(Vec::new());
    people.push(Person {
        full_name: "Ada".into(),
    });
    let mut view = IntoView::into_view(PersonList { people });
    let mut tree = view.view();
    tree.pull_updates();
    assert_eq!(text_values(&tree), ["Ada"]);

    view.state_mut().people.push(Person {
        full_name: "Grace".into(),
    });
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();

    assert_only_existing_updates(&updates);
    assert_eq!(text_values(&tree), ["Ada", "Grace"]);
}

#[test]
fn nested_repeats_keep_distinct_and_shadowed_items_apart() {
    let state = NestedLists {
        rows: Collection::new(vec!["r1".into(), "r2".into()]),
        cols: Collection::new(vec!["c1".into(), "c2".into()]),
    };
    let mut view = IntoView::into_view(state);
    let mut tree = view.view();
    tree.pull_updates();

    let texts = text_values(&tree);
    for expected in ["r1:c1", "r1:c2", "r2:c1", "r2:c2", "shadow c1", "shadow c2"] {
        assert!(
            texts.contains(&expected.to_string()),
            "missing `{expected}`: {texts:?}"
        );
    }
    assert_eq!(texts.len(), 8, "unexpected nested rows: {texts:?}");

    view.state_mut().rows.push("r3".into());
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    assert_only_existing_updates(&updates);

    let texts = text_values(&tree);
    assert!(texts.contains(&"r3:c1".to_string()), "{texts:?}");
    assert!(texts.contains(&"r3:c2".to_string()), "{texts:?}");
    assert!(texts.contains(&"shadow c2".to_string()), "{texts:?}");
    assert_eq!(
        texts.len(),
        12,
        "the outer repeat did not rebuild: {texts:?}"
    );

    // The outer rows are clean now, so this rebuilds the nested repeats in place.
    view.state_mut().cols.push("c3".into());
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    assert_only_existing_updates(&updates);

    let texts = text_values(&tree);
    assert!(texts.contains(&"r3:c3".to_string()), "{texts:?}");
    assert!(texts.contains(&"shadow c3".to_string()), "{texts:?}");
    assert_eq!(
        texts.len(),
        18,
        "the nested repeats did not rebuild: {texts:?}"
    );
}

#[test]
fn repeat_inside_a_component_rebuilds_from_its_own_collection() {
    let mut view = IntoView::into_view(TagListHost::default());
    let mut tree = view.view();
    tree.pull_updates();
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    tree.pull_updates();

    assert_eq!(text_values(&tree), ["Tags"]);

    let add = tree
        .all_nodes()
        .into_iter()
        .find(|id| tree.node(*id).kind == WidgetKind::Button)
        .expect("the component template has no Add button");
    rsfusion::runner::click_public(&mut view, &mut tree, add);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();

    assert_only_existing_updates(&updates);
    assert_eq!(text_values(&tree), ["Tags", "new"]);

    rsfusion::runner::click_public(&mut view, &mut tree, add);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    tree.pull_updates();
    assert_eq!(text_values(&tree), ["Tags", "new", "new"]);
}

#[test]
fn a_repeated_compound_widget_receives_real_attribute_values() {
    let state = CompoundList {
        items: Collection::new(vec!["first".into(), "second".into()]),
    };
    let mut view = IntoView::into_view(state);
    let mut tree = view.view();
    tree.pull_updates();

    assert_eq!(text_values(&tree), ["first", "second"]);

    view.state_mut().items.push("third".into());
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();

    assert_only_existing_updates(&updates);
    let texts = text_values(&tree);
    assert_eq!(texts, ["first", "second", "third"]);
    assert!(
        texts.iter().all(|text| !text.contains("{{")),
        "a compound widget received the literal template: {texts:?}"
    );
}
