//! The declarative table API: `<Header>` columns and repeated `<Row>`s whose
//! `<Cell>`s mount ordinary widgets.

use rsfusion::core::{Collection, Scalar, View};
use rsfusion::runner::IntoView;
use rsfusion::tree::{EltId, InboundUpdate, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};

#[derive(Clone, Default)]
struct Row {
    name: String,
    load: i64,
}

#[derive(Default, View)]
#[view(path = "table_rows.xml")]
struct Form {
    rows: Collection<Row>,
    picked: Scalar<Vec<usize>>,
}

impl Form {
    fn row_clicked(&mut self, _index: usize) {}
}

fn built() -> (rsfusion::decl::Declarative<Form>, WidgetTree) {
    let mut form = Form::default();
    form.rows.set(vec![
        Row {
            name: "alpha".into(),
            load: 20,
        },
        Row {
            name: "beta".into(),
            load: 60,
        },
    ]);
    let mut view = IntoView::into_view(form);
    let tree = view.view();
    (view, tree)
}

fn one(tree: &WidgetTree, kind: WidgetKind) -> EltId {
    let ids: Vec<EltId> = tree
        .all_nodes()
        .into_iter()
        .filter(|id| tree.node(*id).kind == kind)
        .collect();
    assert_eq!(ids.len(), 1, "expected exactly one {kind:?}");
    ids[0]
}

#[test]
fn header_columns_and_rows_reach_the_table() {
    let (_, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);
    let props: Vec<_> = tree
        .pull_updates()
        .into_iter()
        .filter_map(|update| match update {
            InboundUpdate::SetProp {
                id,
                prop: (kind, value),
            } if id == table => Some((kind, value)),
            _ => None,
        })
        .collect();

    assert!(props.iter().any(|(kind, value)| {
        *kind == PropKind::Tabs
            && *value
                == PropValue::Rows(vec![
                    vec!["Name".into(), "3".into()],
                    vec!["Load".into(), "1".into()],
                ])
    }));
    assert!(props.iter().any(|(kind, value)| {
        *kind == PropKind::Rows
            && matches!(value, PropValue::Rows(rows) if rows.len() == 2 && rows.iter().all(Vec::is_empty))
    }));
}

#[test]
fn cells_are_widgets_placed_by_row_and_column() {
    let (_, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);
    let cells: Vec<(EltId, usize, usize)> = tree
        .pull_updates()
        .into_iter()
        .filter_map(|update| match update {
            InboundUpdate::SetCell {
                table: owner,
                child,
                row,
                column,
            } if owner == table => Some((child, row, column)),
            _ => None,
        })
        .collect();

    assert_eq!(cells.len(), 4);
    assert!(cells
        .iter()
        .any(|(_, row, column)| (*row, *column) == (0, 0)));
    assert!(cells
        .iter()
        .any(|(_, row, column)| (*row, *column) == (1, 1)));
    for (child, _, _) in cells {
        assert_eq!(tree.parent(child), Some(table));
    }

    let text: Vec<String> = tree
        .all_nodes()
        .into_iter()
        .filter_map(|id| match tree.node(id).get_prop(PropKind::Text) {
            Some(PropValue::Text(text)) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(text.contains(&"alpha".to_string()));
    assert!(text.contains(&"beta".to_string()));

    assert_eq!(
        tree.all_nodes()
            .into_iter()
            .filter(|id| tree.node(*id).kind == WidgetKind::ProgressBar)
            .count(),
        2
    );
}

#[test]
fn a_changed_collection_rebuilds_the_rows() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);
    let _ = tree.pull_updates();

    view.state_mut().rows.set(vec![Row {
        name: "gamma".into(),
        load: 90,
    }]);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();

    assert!(updates
        .iter()
        .any(|update| matches!(update, InboundUpdate::Destroy { .. })));
    assert!(updates.iter().any(|update| matches!(
        update,
        InboundUpdate::SetProp {
            id,
            prop: (PropKind::Rows, PropValue::Rows(rows)),
        } if *id == table && rows.len() == 1
    )));
    assert_eq!(
        tree.children(table)
            .into_iter()
            .filter(|id| tree.node(*id).table_cell.is_some())
            .count(),
        2
    );
}

#[test]
fn a_selection_still_lands_in_the_selection_field() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);

    rsfusion::runner::write_back_public(
        &mut view,
        &mut tree,
        table,
        PropKind::Selection,
        PropValue::Selection(vec![1]),
    );

    assert_eq!(view.state().picked.get(), &vec![1]);
}
