//! The declarative table API: `<Header>` columns and repeated `<Row>`s whose
//! `<Cell>`s mount ordinary widgets.

use rsfusion::core::{Collection, Scalar, View};
use rsfusion::runner::IntoView;
use rsfusion::tree::{EltId, InboundUpdate, WidgetKind, WidgetTree};
use rsfusion::types::{PropKind, PropValue};

#[derive(Default)]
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

fn table_texts(tree: &WidgetTree, table: EltId) -> Vec<String> {
    tree.children(table)
        .into_iter()
        .filter_map(|id| match tree.node(id).get_prop(PropKind::Text) {
            Some(PropValue::Text(text)) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn row_numbers(tree: &WidgetTree, table: EltId) -> Vec<(usize, usize)> {
    tree.children(table)
        .into_iter()
        .filter_map(|id| tree.node(id).table_cell)
        .collect()
}

#[test]
fn incremental_table_push_and_update_touch_only_changed_rows() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);
    let _ = tree.pull_updates();
    let before = tree.children(table);
    assert_eq!(before.len(), 4);

    view.state_mut().rows.push(Row {
        name: "gamma".into(),
        load: 30,
    });
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    assert!(!updates
        .iter()
        .any(|update| matches!(update, InboundUpdate::Destroy { .. })));
    assert!(before.iter().all(|id| tree.contains(*id)));
    assert_eq!(tree.children(table).len(), 6);
    assert_eq!(table_texts(&tree, table), ["alpha", "beta", "gamma"]);

    // Updating one row replaces only that row's cells.
    let cells_of_row = |tree: &WidgetTree, row: usize| -> Vec<EltId> {
        tree.children(table)
            .into_iter()
            .filter(|id| tree.node(*id).table_cell.map(|(r, _)| r) == Some(row))
            .collect()
    };
    let row_zero_cells = cells_of_row(&tree, 0);
    let row_one_cells = cells_of_row(&tree, 1);
    let row_two_cells = cells_of_row(&tree, 2);
    view.state_mut().rows.update(0, Row {
        name: "omega".into(),
        load: 10,
    });
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    let destroys: Vec<EltId> = updates
        .iter()
        .filter_map(|update| match update {
            InboundUpdate::Destroy { id } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(destroys, row_zero_cells);
    assert!(row_one_cells.iter().all(|id| tree.contains(*id)));
    assert!(row_two_cells.iter().all(|id| tree.contains(*id)));
    assert_eq!(table_texts(&tree, table), ["omega", "beta", "gamma"]);
}

#[test]
fn incremental_table_insert_remove_renumbers_later_rows() {
    let (mut view, mut tree) = built();
    let table = one(&tree, WidgetKind::Table);
    let _ = tree.pull_updates();
    let initial = tree.children(table);
    assert_eq!(row_numbers(&tree, table), [(0, 0), (0, 1), (1, 0), (1, 1)]);

    view.state_mut().rows.insert(0, Row {
        name: "zero".into(),
        load: 5,
    });
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    assert!(!updates
        .iter()
        .any(|update| matches!(update, InboundUpdate::Destroy { .. })));
    assert!(initial.iter().all(|id| tree.contains(*id)));
    assert_eq!(table_texts(&tree, table), ["zero", "alpha", "beta"]);
    assert_eq!(
        row_numbers(&tree, table),
        [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)]
    );

    // Remove the middle row ("alpha"): only its cells disappear, and "beta"
    // shifts from row 2 to row 1.
    let alpha_cells: Vec<EltId> = tree
        .children(table)
        .into_iter()
        .filter(|id| tree.node(*id).table_cell.map(|(row, _)| row) == Some(1))
        .collect();
    let beta_cells: Vec<EltId> = tree
        .children(table)
        .into_iter()
        .filter(|id| tree.node(*id).table_cell.map(|(row, _)| row) == Some(2))
        .collect();
    assert_eq!(alpha_cells.len(), 2);
    assert_eq!(beta_cells.len(), 2);
    view.state_mut().rows.remove(1);
    rsfusion::runner::run_update_pass_public(&mut view, &mut tree);
    let updates = tree.pull_updates();
    let destroys: Vec<EltId> = updates
        .iter()
        .filter_map(|update| match update {
            InboundUpdate::Destroy { id } => Some(*id),
            _ => None,
        })
        .collect();
    assert_eq!(destroys, alpha_cells);
    assert!(beta_cells.iter().all(|id| tree.contains(*id)));
    assert_eq!(table_texts(&tree, table), ["zero", "beta"]);
    assert_eq!(
        row_numbers(&tree, table),
        [(0, 0), (0, 1), (1, 0), (1, 1)]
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
