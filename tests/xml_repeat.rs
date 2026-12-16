//! The `repeat="item in field"` XML directive.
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
fn a_collection_push_rebuilds_with_create_and_destroy() {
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
        updates
            .iter()
            .any(|update| matches!(update, InboundUpdate::Destroy { id } if before.contains(id))),
        "the old rows were not destroyed: {updates:?}"
    );
    assert!(
        updates.iter().any(|update| matches!(
            update,
            InboundUpdate::Create {
                kind: WidgetKind::Text,
                ..
            }
        )),
        "the new rows were not created: {updates:?}"
    );

    let after = text_ids(&tree);
    assert!(
        after.is_disjoint(&before),
        "a rebuilt text node was reused: before={before:?}, after={after:?}"
    );
    assert_eq!(text_values(&tree), ["a", "b", "c"]);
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
