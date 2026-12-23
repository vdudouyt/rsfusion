//! Native `<Table>` backed by `TableWidgetView.java`.
//!
//! Cell limitation (shared with iOS): core table layout does not emit
//! rectangles for logical descendants of a cell widget, so a `<Cell>` must
//! contain one native leaf or native composite control (Button, Text,
//! ProgressBar, SpinBox, ...). Logical container/splitter subtrees inside a
//! cell are unsupported; the Java host warns and hides them while keeping
//! lifecycle entries attached to the cell host.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::types::{PropKind, PropValue, QueryKind};

pub(super) fn apply(
    host: &HostRuntime,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            if let Err(err) = host.set_columns(handle, columns) {
                support::log_error(&format!("table setColumns failed: {err}"));
            }
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let icons = support::collect_markup_icons(rows);
            if let Err(err) = host.set_cell_icons(handle, &icons) {
                support::log_error(&format!("table setCellIcons failed: {err}"));
            }
            if let Err(err) = host.set_rows(handle, rows) {
                support::log_error(&format!("table setRows failed: {err}"));
            }
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            if let Err(err) = host.set_selection(handle, rows) {
                support::log_error(&format!("table setSelection failed: {err}"));
            }
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            set_flag(host, handle, support::GRID_PROP_HEADER, *show, "table header");
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            set_flag(
                host,
                handle,
                support::GRID_PROP_SHOW_GRID,
                *show,
                "table showGrid",
            );
            true
        }
        (PropKind::WordWrap, PropValue::Bool(wrap)) => {
            set_flag(
                host,
                handle,
                support::GRID_PROP_WORD_WRAP,
                *wrap,
                "table wordWrap",
            );
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let height = (*height).clamp(0, i32::MAX as i64) as i32;
            if let Err(err) = host.set_grid_prop(handle, support::GRID_PROP_ROW_HEIGHT, false, height)
            {
                support::log_error(&format!("table setRowHeight failed: {err}"));
            }
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            set_flag(
                host,
                handle,
                support::GRID_PROP_NO_SELECTION,
                *no_selection,
                "table noSelection",
            );
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            set_flag(
                host,
                handle,
                support::GRID_PROP_SCROLL_BAR,
                *show,
                "table scrollBar",
            );
            true
        }
        _ => false,
    }
}

fn set_flag(host: &HostRuntime, handle: u64, code: i32, flag: bool, what: &str) {
    if let Err(err) = host.set_grid_prop(handle, code, flag, 0) {
        support::log_error(&format!("{what} failed: {err}"));
    }
}

pub(super) fn query(_what: QueryKind) -> Option<(i32, i32)> {
    Some(match _what {
        QueryKind::SizeHint => (200, 150),
        QueryKind::MinSizeHint => (80, 60),
    })
}
