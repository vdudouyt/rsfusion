//! `model=` in both directions.
//!
//! The write-back half (a user edits a widget, the view field follows) always
//! worked. The push half did not: a `Scalar` model was sent once at mount and never
//! again, a `Collection` model was sent under `PropKind::Rows` whatever message its
//! widget actually declared, and when two widgets shared one collection only the
//! first of them heard about a change. Every test here fails against that.
//!
//! The template deliberately puts *two* widgets on `name` and *two* on `rows`, since
//! "only the first one gets it" is exactly the failure that a single-widget test
//! cannot see. (Mirroring two text widgets onto one field is a test construct, not a
//! pattern to copy: each keystroke in one rebuilds the other, taking its cursor,
//! selection and undo stack with it.)

use widgetlab::core::{Collection, Scalar, View};
use widgetlab::decl::Declarative;
use widgetlab::runner::IntoView;
use widgetlab::tree::{EltId, InboundUpdate, WidgetKind, WidgetTree};
use widgetlab::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "model_binding.xml")]
struct Form {
    name: Scalar<String>,
    choice: Scalar<String>,
    flag: Scalar<bool>,
    list: Collection<String>,
    rows: Collection<Vec<String>>,
}

/// What one update pass sent, tagged with the element it went to — two `<Table>`s
/// here carry the same message, so a bare `(PropKind, PropValue)` would be ambiguous.
type Sent = Vec<(EltId, PropKind, PropValue)>;

fn pass(view: &mut Declarative<Form>, tree: &mut WidgetTree) -> Sent {
    widgetlab::runner::run_update_pass_public(view, tree);
    tree.pull_updates()
        .into_iter()
        .filter_map(|u| match u {
            InboundUpdate::SetProp { id, prop: (k, v) } => Some((id, k, v)),
            _ => None,
        })
        .collect()
}

fn sent(props: &Sent, id: EltId, kind: PropKind) -> Option<&PropValue> {
    props
        .iter()
        .find(|(i, k, _)| *i == id && *k == kind)
        .map(|(_, _, v)| v)
}

/// Every element of `kind`, in template order.
fn nodes_of(tree: &WidgetTree, kind: WidgetKind) -> Vec<EltId> {
    tree.all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == kind)
        .collect()
}

fn one(tree: &WidgetTree, kind: WidgetKind) -> EltId {
    let ids = nodes_of(tree, kind);
    assert_eq!(ids.len(), 1, "expected exactly one {kind:?} in the template");
    ids[0]
}

/// Built and settled: the collections are seeded before mount and one pass has run,
/// so what a later pass carries is only what the program changed afterwards.
fn settled() -> (Declarative<Form>, WidgetTree) {
    let mut state = Form::default();
    state.list.set(vec!["a".into(), "b".into()]);
    state.rows.set(vec![vec!["r1".into()]]);
    let mut view = IntoView::into_view(state);
    let mut tree = view.view();
    let _ = pass(&mut view, &mut tree);
    (view, tree)
}

#[test]
fn a_scalar_model_reaches_its_widget_when_the_program_changes_it() {
    let (mut view, mut tree) = settled();
    let field = one(&tree, WidgetKind::TextField);
    let combo = one(&tree, WidgetKind::ComboBox);
    let check = one(&tree, WidgetKind::CheckBox);

    view.state_mut().name.set("Bob".into());
    view.state_mut().choice.set("two".into());
    view.state_mut().flag.set(true);
    let props = pass(&mut view, &mut tree);

    // Each under the message its own widget declared for `model=`.
    assert_eq!(sent(&props, field, PropKind::Text), Some(&PropValue::Text("Bob".into())));
    assert_eq!(sent(&props, combo, PropKind::Text), Some(&PropValue::Text("two".into())));
    assert_eq!(sent(&props, check, PropKind::Checked), Some(&PropValue::Bool(true)));
}

#[test]
fn every_widget_on_a_shared_scalar_model_is_updated() {
    let (mut view, mut tree) = settled();
    let field = one(&tree, WidgetKind::TextField);
    let area = one(&tree, WidgetKind::TextArea);

    view.state_mut().name.set("Bob".into());
    let props = pass(&mut view, &mut tree);

    assert_eq!(sent(&props, field, PropKind::Text), Some(&PropValue::Text("Bob".into())));
    assert_eq!(sent(&props, area, PropKind::Text), Some(&PropValue::Text("Bob".into())));
}

#[test]
fn a_collection_model_travels_under_its_widgets_own_message() {
    let (mut view, mut tree) = settled();
    let list = one(&tree, WidgetKind::ListBox);

    view.state_mut().list.push("c".into());
    let props = pass(&mut view, &mut tree);

    assert_eq!(
        sent(&props, list, PropKind::Options),
        Some(&PropValue::Options(vec!["a".into(), "b".into(), "c".into()])),
    );
    // Not under `Rows`, which is the `<Table>`'s message. No backend has an arm for
    // a `Rows` message carrying options, so that update would be dropped on the floor
    // — the list would populate at mount and then never change again.
    assert!(sent(&props, list, PropKind::Rows).is_none());
}

#[test]
fn every_widget_on_a_shared_collection_model_is_updated() {
    let (mut view, mut tree) = settled();
    let tables = nodes_of(&tree, WidgetKind::Table);
    assert_eq!(tables.len(), 2);

    view.state_mut().rows.push(vec!["r2".into()]);
    let props = pass(&mut view, &mut tree);

    let expected = PropValue::Rows(vec![vec!["r1".into()], vec!["r2".into()]]);
    for (i, table) in tables.iter().enumerate() {
        assert_eq!(
            sent(&props, *table, PropKind::Rows),
            Some(&expected),
            "table {i} never heard about the new row",
        );
    }
}

#[test]
fn a_model_nobody_touched_pushes_nothing() {
    let (mut view, mut tree) = settled();
    assert!(pass(&mut view, &mut tree).is_empty());

    view.state_mut().name.set("Bob".into());
    assert!(!pass(&mut view, &mut tree).is_empty());

    // And it settles again: a model field is pushed when it changes, not every pass.
    assert!(pass(&mut view, &mut tree).is_empty());
}

#[test]
fn a_user_edit_is_not_pushed_back_at_the_widget_that_made_it() {
    let (mut view, mut tree) = settled();
    let field = one(&tree, WidgetKind::TextField);
    let area = one(&tree, WidgetKind::TextArea);

    widgetlab::runner::write_back_public(
        &mut view,
        &mut tree,
        field,
        PropKind::Text,
        PropValue::Text("typed".into()),
    );
    assert_eq!(view.state().name.get(), "typed");

    let props = pass(&mut view, &mut tree);

    // Nothing goes back to the widget the edit came from: re-sending text it already
    // holds would move the caret to the end of a field the user is typing in.
    assert_eq!(sent(&props, field, PropKind::Text), None);
    // Its sibling on the same model field is a different matter, and does get it.
    assert_eq!(sent(&props, area, PropKind::Text), Some(&PropValue::Text("typed".into())));
}

/// The failure this fix's *own first attempt* shipped with, which every test above
/// stayed green through: a backend keeps its own no-op filter keyed on what it last
/// **received**. Suppressing the echo leaves that filter stale, so resetting a field
/// to the value it mounted with looked like a no-op and never reached the widget —
/// the greeter's Clear button did nothing at all. `push_model_prop` restates the
/// widget's own value first to bust it.
#[test]
fn resetting_a_field_to_its_mounted_value_still_reaches_the_widget() {
    let (mut view, mut tree) = settled();
    let field = one(&tree, WidgetKind::TextField);

    // The user types over a field that mounted empty.
    widgetlab::runner::write_back_public(
        &mut view,
        &mut tree,
        field,
        PropKind::Text,
        PropValue::Text("Bob".into()),
    );
    let _ = pass(&mut view, &mut tree);

    // The program resets it to "" — which is exactly what the backend last received.
    view.state_mut().name.set(String::new());
    let props = pass(&mut view, &mut tree);

    let texts: Vec<&PropValue> = props
        .iter()
        .filter(|(i, k, _)| *i == field && *k == PropKind::Text)
        .map(|(_, _, v)| v)
        .collect();
    assert_eq!(
        texts,
        vec![&PropValue::Text("Bob".into()), &PropValue::Text(String::new())],
        "the widget's own value has to be restated before the reset, or a backend \
         filtering on what it last received drops the reset on the floor",
    );
}

#[test]
fn a_write_back_under_another_message_leaves_the_model_prop_alone() {
    let (mut view, mut tree) = settled();
    let list = one(&tree, WidgetKind::ListBox);

    // A `<ListBox>` reports a `Selection` while its model carries `Options`. Recording
    // that as the node's option list would describe the widget wrongly, and the next
    // real change would be compared against a value the widget never had.
    widgetlab::runner::write_back_public(
        &mut view,
        &mut tree,
        list,
        PropKind::Selection,
        PropValue::Selection(vec![1]),
    );

    assert_eq!(
        tree.node(list).get_prop(PropKind::Options),
        Some(&PropValue::Options(vec!["a".into(), "b".into()])),
    );
}
