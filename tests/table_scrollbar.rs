//! `scrollbar=` is a table attribute like `header=` or `showgrid=`: a literal
//! bool, or a bound `Scalar<bool>`, reaching the port as `PropKind::ScrollBar`.
//! Omitted, it sends nothing and the port keeps its default (shown).

use rsfusion::core::{Collection, Scalar, View};
use rsfusion::runner::IntoView;
use rsfusion::tree::{EltId, InboundUpdate, WidgetKind};
use rsfusion::types::{PropKind, PropValue};

#[derive(Default, View)]
#[view(path = "table_scrollbar.xml")]
struct Form {
    rows: Collection<Vec<String>>,
    scrolling: Scalar<bool>,
}

fn tables_and_props() -> (Vec<EltId>, Vec<(EltId, PropValue)>) {
    let mut form = Form::default();
    form.rows.set(vec![vec!["r1".into()]]);
    form.scrolling.set(true);

    let mut view = IntoView::into_view(form);
    let mut tree = view.view();
    let tables: Vec<_> = tree
        .all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == WidgetKind::Table)
        .collect();
    let scroll_props = tree
        .pull_updates()
        .into_iter()
        .filter_map(|u| match u {
            InboundUpdate::SetProp {
                id,
                prop: (PropKind::ScrollBar, value),
            } => Some((id, value)),
            _ => None,
        })
        .collect();
    (tables, scroll_props)
}

#[test]
fn a_literal_false_hides_the_scrollbar() {
    let (tables, props) = tables_and_props();
    assert_eq!(tables.len(), 3);
    assert!(props.contains(&(tables[0], PropValue::Bool(false))));
}

#[test]
fn a_bound_scalar_reaches_the_table() {
    let (tables, props) = tables_and_props();
    assert!(props.contains(&(tables[1], PropValue::Bool(true))));
}

#[test]
fn an_omitted_attribute_sends_nothing() {
    let (tables, props) = tables_and_props();
    assert!(props.iter().all(|(id, _)| *id != tables[2]));
}
