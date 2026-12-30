//! `rs-selection=` names a field of its own, separate from `rs-model=`.
//!
//! A `<Table>` models rows and reports selected rows. Those are two shapes, so
//! sending both to the one field `rs-model=` names cannot work: `apply_to_scalar` drops
//! a value the field cannot hold, and the selection was lost in silence — the widget
//! could report a click and the program would never see it. These tests pin the
//! second field, and pin that an element naming no `rs-selection=` is unaffected.
//!
//! The field travels both ways, so the tests come in halves: what the widget reports
//! reaching the field, and what the program puts in the field reaching the widget.

use rsfusion::core::{Collection, Scalar, View};
use rsfusion::decl::Declarative;
use rsfusion::runner::IntoView;
use rsfusion::tree::{EltId, InboundUpdate, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "table_selection.xml")]
struct Form {
    rows: Collection<Vec<String>>,
    picked: Scalar<Vec<usize>>,
    list: Collection<String>,
}

fn one(tree: &WidgetTree, kind: WidgetKind) -> EltId {
    let ids: Vec<EltId> = tree
        .all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == kind)
        .collect();
    assert_eq!(ids.len(), 1, "expected exactly one {kind:?} in the template");
    ids[0]
}

fn built() -> (Declarative<Form>, WidgetTree) {
    let mut state = Form::default();
    state.rows.set(vec![vec!["r1".into()], vec!["r2".into()], vec!["r3".into()]]);
    state.list.set(vec!["a".into(), "b".into()]);
    let mut view = IntoView::into_view(state);
    let tree = view.view();
    (view, tree)
}

/// One update pass, and what it sent — in order, which is the point of two of the
/// tests below.
fn pass(view: &mut Declarative<Form>, tree: &mut WidgetTree) -> Vec<(EltId, PropKind)> {
    rsfusion::runner::run_update_pass_public(view, tree);
    tree.pull_updates()
        .into_iter()
        .filter_map(|u| match u {
            InboundUpdate::SetProp { id, prop: (k, _) } => Some((id, k)),
            _ => None,
        })
        .collect()
}

fn select(view: &mut Declarative<Form>, tree: &mut WidgetTree, id: EltId, rows: Vec<usize>) {
    rsfusion::runner::write_back_public(
        view,
        tree,
        id,
        PropKind::Selection,
        PropValue::Selection(rows),
    );
}

#[test]
fn a_table_selection_lands_in_the_field_selection_names() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);

    select(&mut view, &mut tree, table, vec![2]);

    assert_eq!(view.state().picked.get(), &vec![2]);
}

#[test]
fn a_table_selection_leaves_the_row_model_alone() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);

    select(&mut view, &mut tree, table, vec![2]);

    // The failure this replaces was the reverse of a clobber: aimed at `rows`, the
    // selection was dropped for having the wrong shape and vanished. Pin both halves
    // — the rows survive, and (above) the selection arrived somewhere.
    assert_eq!(
        view.state().rows.get(),
        &[vec!["r1".to_string()], vec!["r2".into()], vec!["r3".into()]],
    );
}

#[test]
fn an_element_naming_no_selection_field_still_reports_into_its_model() {
    let (mut view, mut tree) = built();
    let list = one(&tree, WidgetKind::ListBox);

    // A `<ListBox rs-model="list"/>` has one field and reports its selection into it.
    // Nothing here should change for it, so the shape mismatch still applies and the
    // options stand — what matters is that the write reached `list` and not `picked`.
    select(&mut view, &mut tree, list, vec![1]);

    assert_eq!(view.state().picked.get(), &Vec::<usize>::new());
    assert_eq!(view.state().list.get(), &["a".to_string(), "b".into()]);
}

#[test]
fn a_selection_the_program_sets_reaches_the_table() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);
    let _ = pass(&mut view, &mut tree);

    view.state_mut().picked.set(vec![2]);

    assert!(pass(&mut view, &mut tree).contains(&(table, PropKind::Selection)));
}

#[test]
fn rows_are_sent_before_the_selection_that_names_them() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);

    // Both dirty in one pass, which is how a program repopulates and reselects —
    // and the only order that works, since filling a table drops what was selected.
    view.state_mut().rows.set(vec![vec!["x".into()], vec!["y".into()]]);
    view.state_mut().picked.set(vec![1]);

    let sent = pass(&mut view, &mut tree);
    let at = |k| sent.iter().position(|e| *e == (table, k));
    assert!(at(PropKind::Rows) < at(PropKind::Selection));
    assert!(at(PropKind::Selection).is_some());
}
