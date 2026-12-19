use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;
use std::os::raw::c_int;

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let tree = backend.alloc_child::<QTreeWidget>();
    TreeWidget_init(tree, native_parent);
    // Read-only, whole-row selection. A tree carries a vector of selected
    // top-level rows, so use the extended mode rather than a table's single row.
    QAbstractItemView_setEditTriggers(tree as *mut c_void, 0);
    QAbstractItemView_setSelectionBehavior(tree as *mut c_void, 1);
    QAbstractItemView_setSelectionMode(tree as *mut c_void, 3);
    QWidget_setContextMenuPolicy(tree as *mut QWidget, 3); // Qt::CustomContextMenu

    connect_tree_item_clicked(tree, move |item, _column| {
        if (*self_ptr).suppress_echo {
            return;
        }
        if let Some(row) = tree_top_level_row(tree, item) {
            (&mut *self_ptr).fire_event(id, Event::RowClicked(row));
        }
    });
    connect_tree_item_double_clicked(tree, move |item, _column| {
        if (*self_ptr).suppress_echo {
            return;
        }
        if let Some(row) = tree_top_level_row(tree, item) {
            (&mut *self_ptr).fire_event(id, Event::RowDoubleClicked(row));
        }
    });
    // Selection can also move from the keyboard, where no click is delivered.
    connect_tree_selection_changed(tree, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        let rows = tree_selected_rows(tree);
        (&mut *self_ptr).fire_event(id, Event::SelectionChanged(rows));
    });
    connect_tree_custom_context_menu(tree, move |x, y| {
        if (*self_ptr).suppress_echo {
            return;
        }
        let point = QPoint { x, y };
        let item = TreeWidget_itemAt(tree, &point);
        let row = tree_top_level_row(tree, item);
        (&mut *self_ptr).fire_event(
            id,
            Event::ContextMenuRequest {
                row,
                x: Some(x),
                y: Some(y),
            },
        );
    });

    // A tree's columns can be clicked for sorting the same way a table's can.
    let header = TreeView_header(tree as *const c_void);
    if !header.is_null() {
        connect_section_clicked(header, move |column| {
            if (*self_ptr).suppress_echo {
                return;
            }
            (&mut *self_ptr).fire_event(id, Event::HeaderClicked(column as usize));
        });
    }

    tree as *mut c_void
}

pub(crate) unsafe fn apply(
    backend: &mut Qt5Backend,
    _id: EltId,
    widget: *mut c_void,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    let tree = widget as *mut QTreeWidget;
    match (kind, value) {
        // `<Column name="…"/>` children: the first cell is the header label.
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let labels: Vec<String> = columns
                .iter()
                .map(|column| column.first().cloned().unwrap_or_default())
                .collect();
            tree_set_headers(tree, &labels);
            true
        }
        // Each row is `[depth, cell0, cell1, …]`; the depth cell is not text.
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            tree_clear(tree);

            // `stack[n]` is the most recent item at depth n, so a row at depth
            // n+1 can be attached to it. `tops[n]` is the top-level row that
            // item belongs to, inherited by all its descendants.
            let mut stack: Vec<*mut QTreeWidgetItem> = Vec::new();
            let mut tops: Vec<usize> = Vec::new();
            let mut next_top = 0usize;
            let mut widest = 0usize;

            for row in rows {
                let requested = row
                    .first()
                    .and_then(|depth| depth.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                // A malformed first row (or a depth gap) is clamped to the
                // deepest level that actually exists rather than dropped.
                let depth = requested.min(stack.len());
                let cells = row.get(1..).unwrap_or(&[]);
                widest = widest.max(cells.len());

                let (parent, top) = if depth == 0 {
                    (std::ptr::null_mut(), next_top)
                } else {
                    (stack[depth - 1], tops[depth - 1])
                };
                let item = tree_add_item(tree, parent, cells, top);
                if !parent.is_null() {
                    // Nested rows are only useful when their parent is open.
                    TreeItem_setExpanded(parent, true);
                }

                stack.truncate(depth);
                tops.truncate(depth);
                stack.push(item);
                tops.push(top);
                if depth == 0 {
                    next_top += 1;
                }
            }

            // Without `<Column>` children there is still one column per cell.
            if TreeWidget_columnCount(tree) < widest as c_int {
                TreeWidget_setColumnCount(tree, widest as c_int);
            }
            backend.suppress_echo = was_suppressed;
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            QAbstractItemView_clearSelection(tree as *mut c_void);
            let count = TreeWidget_topLevelItemCount(tree);
            for &row in rows {
                if row < count as usize {
                    let item = TreeWidget_topLevelItem(tree, row as c_int);
                    if !item.is_null() {
                        TreeItem_setSelected(item, true);
                    }
                }
            }
            backend.suppress_echo = was_suppressed;
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            TreeView_setHeaderHidden(tree as *mut c_void, !*show);
            true
        }
        // A QTreeView has no grid API. Alternating row colours are the closest
        // native, non-CSS visual that `showgrid` can sensibly toggle.
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            QAbstractItemView_setAlternatingRowColors(tree as *mut c_void, *show);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let height = (*height).clamp(0, i32::MAX as i64) as c_int;
            let header = TreeView_header(tree as *const c_void);
            if !header.is_null() {
                // The style's ~19px section minimum would otherwise clamp a
                // deliberately compact row height on us.
                QHeaderView_setMinimumSectionSize(header, 12);
                QHeaderView_setDefaultSectionSize(header, height);
            }
            true
        }
        _ => false,
    }
}
