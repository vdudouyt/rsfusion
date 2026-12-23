//! Native `<Tree>` backed by `TreeWidgetView.java`.
//!
//! Tree rows use the single uniform `rowheight` (default 44dp); per-cell
//! markup `rowheight=` overrides are intentionally ignored, matching the iOS
//! Tree port. Selections and row callbacks use top-level row indexes. Tree has
//! no `SetCell` protocol because core only attaches cell widgets to Table.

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
                support::log_error(&format!("tree setColumns failed: {err}"));
            }
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let icons = support::collect_markup_icons(rows);
            if let Err(err) = host.set_cell_icons(handle, &icons) {
                support::log_error(&format!("tree setCellIcons failed: {err}"));
            }
            if let Err(err) = host.set_rows(handle, rows) {
                support::log_error(&format!("tree setRows failed: {err}"));
            }
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            if let Err(err) = host.set_selection(handle, rows) {
                support::log_error(&format!("tree setSelection failed: {err}"));
            }
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            set_flag(host, handle, support::GRID_PROP_HEADER, *show, "tree header");
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            set_flag(
                host,
                handle,
                support::GRID_PROP_SHOW_GRID,
                *show,
                "tree showGrid",
            );
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let height = (*height).clamp(0, i32::MAX as i64) as i32;
            if let Err(err) = host.set_grid_prop(handle, support::GRID_PROP_ROW_HEIGHT, false, height)
            {
                support::log_error(&format!("tree setRowHeight failed: {err}"));
            }
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            set_flag(
                host,
                handle,
                support::GRID_PROP_NO_SELECTION,
                *no_selection,
                "tree noSelection",
            );
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            set_flag(
                host,
                handle,
                support::GRID_PROP_SCROLL_BAR,
                *show,
                "tree scrollBar",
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

pub(super) fn query(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (200, 150),
        QueryKind::MinSizeHint => (80, 60),
    })
}
