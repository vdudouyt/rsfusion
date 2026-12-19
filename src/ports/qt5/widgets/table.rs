use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::{EltId, Event};
use std::ffi::c_void;

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let table = backend.alloc_child::<QTableWidget>();
    QTableWidget_init(table, 0, 0, native_parent);
    QAbstractItemView_setEditTriggers(table as *mut c_void, 0);
    QAbstractItemView_setSelectionBehavior(table as *mut c_void, 1);
    QAbstractItemView_setSelectionMode(table as *mut c_void, 1);
    QWidget_hide(QTableView_verticalHeader(table) as *mut QWidget);
    // Columns are sized from their declared weights against the width
    // there is (see `apply_column_widths`), so they always come to
    // exactly it — no stretch to add, and nothing to scroll sideways to.
    // The policy is belt to that braces: if Qt ever disagrees by a
    // rounding pixel, the answer is to clip, not to grow a scrollbar.
    QAbstractScrollArea_setHorizontalScrollBarPolicy(table as *mut c_void, 1);
    let hdr = QTableView_horizontalHeader(table);
    QHeaderView_setSectionsClickable(hdr, true);
    // Custom context menu for right-click
    QWidget_setContextMenuPolicy(table as *mut QWidget, 3); // Qt::CustomContextMenu
    connect_cell_pressed(table, move |row, _col| {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::RowClicked(row as usize));
    });
    // `itemSelectionChanged` rather than the press above: arrow keys move
    // the selection without pressing a cell, and a model that missed those
    // would answer a keyboard shortcut with the row the user last clicked.
    // The view is SingleSelection + SelectRows, so `currentRow` is the
    // whole selection.
    connect_selection_changed(table, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        let row = QTableWidget_currentRow(table);
        if row < 0 {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::SelectionChanged(vec![row as usize]));
    });
    connect_cell_double_clicked(table, move |row, _col| {
        (&mut *self_ptr).fire_event(id, Event::RowDoubleClicked(row as usize));
    });
    connect_custom_context_menu(table as *mut c_void, move |x, y| {
        if (*self_ptr).suppress_echo {
            return;
        }
        let row = QTableView_rowAt(table as *const c_void, y);
        let row = (row >= 0).then_some(row as usize);
        (&mut *self_ptr).fire_event(
            id,
            Event::ContextMenuRequest {
                row,
                x: Some(x),
                y: Some(y),
            },
        );
    });
    // Header click for sorting
    let header = QTableView_horizontalHeader(table);
    connect_section_clicked(header, move |col| {
        (&mut *self_ptr).fire_event(id, Event::HeaderClicked(col as usize));
    });
    // Cell widgets are plain viewport children, so both scrollbars have to
    // move them whenever the table scrolls. The callbacks run after Qt has
    // updated the viewport positions.
    let vbar = QAbstractScrollArea_verticalScrollBar(table as *const c_void);
    if !vbar.is_null() {
        connect_scroll_bar_value_changed(vbar, move |_| {
            (&mut *self_ptr).layout_table_cells(id);
        });
    }
    let hbar = QAbstractScrollArea_horizontalScrollBar(table as *const c_void);
    if !hbar.is_null() {
        connect_scroll_bar_value_changed(hbar, move |_| {
            (&mut *self_ptr).layout_table_cells(id);
        });
    }
    // Watched for its own resizes: the columns are a share of the
    // viewport, and the viewport narrows on its own whenever the rows
    // grow past it and Qt puts a vertical scrollbar in.
    let viewport = QAbstractScrollArea_viewport(table as *const c_void);
    if !viewport.is_null() {
        backend.table_viewports.push((viewport as *mut c_void, id));
        backend.watch_resizes(viewport as *mut c_void);
    }
    table as *mut c_void
}
