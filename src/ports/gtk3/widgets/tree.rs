//! `<Tree>` — a native `GtkTreeView` backed by a `GtkTreeStore` inside a
//! `GtkScrolledWindow`. Rows are `[depth, cell0, cell1, …]`; everything the
//! view reports (selection, clicks, context menu) uses top-level row indexes.

use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use super::cell_model::{self, ColumnSpec};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue};
use std::ffi::c_void;
use std::os::raw::c_int;
use std::ptr;

pub(crate) struct TreeState {
    pub scrolled: *mut GtkWidget,
    pub tree: *mut GtkWidget,
    pub model: *mut c_void,
    pub columns: Vec<ColumnSpec>,
    pub model_cols: usize,
    pub rows: Vec<Vec<String>>,
    pub row_count: usize,
    pub widest: usize,
    pub default_row_height: i32,
    pub header: bool,
    pub show_grid: bool,
    pub no_selection: bool,
    pub refit: Option<(i32, Vec<ColumnSpec>)>,
}

impl TreeState {
    fn default_height() -> i32 {
        24
    }
}

pub(crate) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let scrolled = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
    gtk_scrolled_window_set_overlay_scrolling(scrolled, 0);
    gtk_scrolled_window_set_policy(scrolled, GTK_POLICY_AUTOMATIC, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_shadow_type(scrolled, GTK_SHADOW_ETCHED_IN);

    let store = rsf_gtk_table_tree_store_new(1);
    let tree = gtk_tree_view_new_with_model(store);
    if !store.is_null() {
        g_object_unref(store);
    }
    rsf_gtk_tree_view_init(tree);
    rsf_gtk_tree_view_set_selection_mode(tree, 2); // multiple top-level rows
    gtk_widget_set_can_focus(tree, 1);
    gtk_container_add(scrolled, tree);

    backend.trees.insert(
        id,
        TreeState {
            scrolled,
            tree,
            model: store,
            columns: Vec::new(),
            model_cols: 1,
            rows: Vec::new(),
            row_count: 0,
            widest: 0,
            default_row_height: TreeState::default_height(),
            header: true,
            show_grid: true,
            no_selection: false,
            refit: None,
        },
    );
    callbacks::connect_table_selection(tree, self_ptr, id);
    callbacks::connect_table_button(tree, self_ptr, id);
    callbacks::connect_table_size(tree, self_ptr, id);
    scrolled
}

fn effective_specs(specs: &[ColumnSpec], widest: usize) -> Vec<ColumnSpec> {
    let count = specs.len().max(widest);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        if let Some(spec) = specs.get(i) {
            out.push(spec.clone());
        } else {
            out.push(ColumnSpec {
                title: String::new(),
                weight: 1,
                width: 0,
                align_x: 0.0,
                pango_align: 0,
            });
        }
    }
    out
}

unsafe fn connect_header_columns(backend: *mut Gtk3Backend, id: EltId, tree: *mut GtkWidget, count: usize) {
    for i in 0..count {
        let column = rsf_gtk_tree_view_get_column(tree, i as c_int);
        if !column.is_null() {
            callbacks::connect_header_clicked(column, backend, id);
        }
    }
}

unsafe fn fill_model(backend: &mut Gtk3Backend, id: EltId) {
    let (model, tree, model_cols, specs, rows, default_height) = match backend.trees.get(&id) {
        Some(state) => (
            state.model,
            state.tree,
            state.model_cols,
            state.columns.clone(),
            state.rows.clone(),
            state.default_row_height,
        ),
        None => return,
    };
    if model.is_null() {
        return;
    }
    let (fg, bg) = backend
        .colors
        .get(&id)
        .copied()
        .unwrap_or((Color::Inherit, Color::Inherit));
    let mut prepared = cell_model::prepare_rows(
        &rows,
        &specs,
        fg,
        bg,
        default_height,
        true,
    );
    let mut inputs: Vec<RsfTreeRowData> = Vec::with_capacity(prepared.len());
    for row in prepared.iter() {
        inputs.push(RsfTreeRowData {
            depth: row.depth,
            cells: row.cells.as_ptr(),
            cell_count: row.cells.len() as c_int,
            row_height: row.row_height,
            top: row.top,
        });
    }
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    rsf_gtk_table_tree_store_fill(
        model,
        model_cols as c_int,
        inputs.as_ptr(),
        inputs.len() as c_int,
    );
    for row in prepared.iter_mut() {
        row.free_icons();
    }
    rsf_gtk_tree_view_expand_all(tree);
    let selection = backend.selections.get(&id).cloned().unwrap_or_default();
    let valid: Vec<c_int> = selection
        .into_iter()
        .filter(|&r| r < rows.len())
        .map(|r| r as c_int)
        .collect();
    rsf_gtk_tree_view_select_rows(tree, valid.as_ptr(), valid.len() as c_int);
    backend.suppress_echo = prev;
    if let Some(state) = backend.trees.get_mut(&id) {
        state.row_count = rows.len();
    }
    refit_columns(backend, id);
}

unsafe fn rebuild_columns(backend: &mut Gtk3Backend, id: EltId) {
    let (tree, specs, rows) = match backend.trees.get(&id) {
        Some(state) => (state.tree, state.columns.clone(), state.rows.clone()),
        None => return,
    };
    let widest = rows
        .iter()
        .map(|r| r.len().saturating_sub(1))
        .max()
        .unwrap_or(0);
    let effective = effective_specs(&specs, widest);
    let model_cols = effective.len().max(1);
    let new_store = rsf_gtk_table_tree_store_new(model_cols as c_int);
    rsf_gtk_tree_view_set_model(tree, new_store);
    if !new_store.is_null() {
        g_object_unref(new_store);
    }
    rsf_gtk_tree_view_clear_columns(tree);
    for (i, spec) in effective.iter().enumerate() {
        let title = support::cstring(&spec.title);
        rsf_gtk_tree_view_add_column(
            tree,
            i as c_int,
            model_cols as c_int,
            title.as_ptr(),
            spec.align_x,
        );
    }
    let _ = specs;
    if let Some(state) = backend.trees.get_mut(&id) {
        state.columns = effective.clone();
        state.model_cols = model_cols;
        state.model = new_store;
        state.widest = widest;
        state.refit = None;
    }
    connect_header_columns(backend as *mut Gtk3Backend, id, tree, effective.len());
    fill_model(backend, id);
}

pub(crate) unsafe fn refit_columns(backend: &mut Gtk3Backend, id: EltId) {
    let (tree, scrolled, specs, last_refit) = match backend.trees.get(&id) {
        Some(state) => (
            state.tree,
            state.scrolled,
            state.columns.clone(),
            state.refit.clone(),
        ),
        None => return,
    };
    if tree.is_null() || specs.is_empty() {
        return;
    }
    let mut usable = rsf_gtk_table_viewport_width(scrolled, tree);
    if usable < 8 {
        usable = gtk_widget_get_allocated_width(tree);
    }
    if usable < 8 {
        return;
    }
    if let Some((w, ref_specs)) = last_refit {
        if w == usable && ref_specs == specs {
            return;
        }
    }
    let theme = crate::theme::cached_shared();
    let mins: Vec<i32> = specs
        .iter()
        .map(|spec| {
            if spec.title.trim().is_empty() {
                12
            } else {
                let (text_w, _) = support::measure_text(&theme.ui_font, &spec.title);
                (text_w + 18).max(28)
            }
        })
        .collect();
    let widths = cell_model::fit_columns_min(&specs, usable, &mins);
    for (i, width) in widths.iter().enumerate() {
        rsf_gtk_tree_view_set_column_width(tree, i as c_int, *width, 0);
    }
    if let Some(state) = backend.trees.get_mut(&id) {
        state.refit = Some((usable, specs));
    }
}

unsafe fn set_selection(backend: &mut Gtk3Backend, id: EltId, rows: &[usize]) {
    let (tree, row_count) = match backend.trees.get(&id) {
        Some(state) => (state.tree, state.row_count),
        None => return,
    };
    if tree.is_null() {
        return;
    }
    let valid: Vec<c_int> = rows
        .iter()
        .copied()
        .filter(|&r| r < row_count)
        .map(|r| r as c_int)
        .collect();
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    rsf_gtk_tree_view_select_rows(tree, valid.as_ptr(), valid.len() as c_int);
    backend.suppress_echo = prev;
}

pub(crate) unsafe fn refresh_colors(backend: &mut Gtk3Backend, id: EltId) {
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    fill_model(backend, id);
    backend.suppress_echo = prev;
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    _widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let specs = cell_model::parse_columns(columns);
            if let Some(state) = backend.trees.get_mut(&id) {
                state.columns = specs;
                state.refit = None;
            }
            rebuild_columns(backend, id);
            true
        }
        (PropKind::Tabs, PropValue::Options(labels)) => {
            let rows: Vec<Vec<String>> = labels.iter().map(|l| vec![l.clone()]).collect();
            let specs = cell_model::parse_columns(&rows);
            if let Some(state) = backend.trees.get_mut(&id) {
                state.columns = specs;
                state.refit = None;
            }
            rebuild_columns(backend, id);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let widest = rows
                .iter()
                .map(|r| r.len().saturating_sub(1))
                .max()
                .unwrap_or(0);
            let needs_schema = match backend.trees.get(&id) {
                Some(state) => {
                    let effective = effective_specs(&state.columns, widest);
                    effective.len() != state.model_cols || state.model_cols <= 1 && effective.len() > 1
                }
                None => false,
            };
            if let Some(state) = backend.trees.get_mut(&id) {
                state.rows = rows.clone();
                state.row_count = rows.len();
                state.widest = widest;
            }
            if needs_schema {
                rebuild_columns(backend, id);
            } else if let Some(state) = backend.trees.get_mut(&id) {
                let effective = effective_specs(&state.columns, widest);
                if effective.len() > state.columns.len() && !effective.is_empty() {
                    state.columns = effective;
                }
                fill_model(backend, id);
            } else {
                fill_model(backend, id);
            }
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            backend.selections.insert(id, rows.clone());
            set_selection(backend, id, rows);
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            let tree = match backend.trees.get_mut(&id) {
                Some(state) => {
                    state.header = *show;
                    state.tree
                }
                None => return false,
            };
            rsf_gtk_tree_view_set_headers_visible(tree, if *show { 1 } else { 0 });
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            let tree = match backend.trees.get_mut(&id) {
                Some(state) => {
                    state.show_grid = *show;
                    state.tree
                }
                None => return false,
            };
            rsf_gtk_tree_view_set_grid_lines(tree, if *show { 1 } else { 0 });
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let h = (*height).clamp(1, i32::MAX as i64) as i32;
            if let Some(state) = backend.trees.get_mut(&id) {
                state.default_row_height = h;
            }
            let prev = backend.suppress_echo;
            backend.suppress_echo = true;
            fill_model(backend, id);
            backend.suppress_echo = prev;
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            let tree = match backend.trees.get_mut(&id) {
                Some(state) => {
                    state.no_selection = *no_selection;
                    state.tree
                }
                None => return false,
            };
            rsf_gtk_tree_view_set_selection_mode(tree, if *no_selection { 0 } else { 2 });
            if *no_selection {
                let prev = backend.suppress_echo;
                backend.suppress_echo = true;
                rsf_gtk_tree_view_select_rows(tree, ptr::null(), 0);
                backend.suppress_echo = prev;
            }
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_size_allocate(backend: &mut Gtk3Backend, id: EltId) {
    refit_columns(backend, id);
}

pub(crate) unsafe fn on_scroll(backend: &mut Gtk3Backend, id: EltId) {
    refit_columns(backend, id);
}

pub(crate) unsafe fn on_selection_changed(backend: &mut Gtk3Backend, id: EltId) {
    if backend.suppress_echo || backend.dropping {
        return;
    }
    let tree = match backend.trees.get(&id) {
        Some(state) => state.tree,
        None => return,
    };
    if tree.is_null() {
        return;
    }
    let mut rows = [0 as c_int; 256];
    let count = rsf_gtk_tree_view_selected_rows(tree, rows.as_mut_ptr(), rows.len() as c_int);
    let mut selected: Vec<usize> = rows[..(count.max(0) as usize).min(rows.len())]
        .iter()
        .filter(|&&r| r >= 0)
        .map(|&r| r as usize)
        .collect();
    selected.sort_unstable();
    selected.dedup();
    backend.selections.insert(id, selected.clone());
    backend.fire_event(id, Event::SelectionChanged(selected));
}

pub(crate) unsafe fn on_button_press(
    backend: &mut Gtk3Backend,
    id: EltId,
    _widget: *mut GtkWidget,
    button: i32,
    x: i32,
    y: i32,
    clicks: i32,
) -> bool {
    if backend.suppress_echo || backend.dropping {
        return false;
    }
    let tree = match backend.trees.get(&id) {
        Some(state) => state.tree,
        None => return false,
    };
    if tree.is_null() {
        return false;
    }
    let mut row = -1;
    let mut col = -1;
    let hit = rsf_gtk_tree_view_hit_test(tree, x, y, &mut row, &mut col) != 0 && row >= 0;
    if button == 3 {
        backend.fire_event(
            id,
            Event::ContextMenuRequest {
                row: if hit { Some(row as usize) } else { None },
                x: Some(x),
                y: Some(y),
            },
        );
        return false;
    }
    if button == 1 && hit {
        if clicks >= 2 {
            backend.fire_event(id, Event::RowDoubleClicked(row as usize));
        } else {
            backend.fire_event(id, Event::RowClicked(row as usize));
        }
    }
    false
}

pub(crate) unsafe fn on_header_clicked(backend: &mut Gtk3Backend, id: EltId, column: *mut c_void) {
    if backend.dropping {
        return;
    }
    let tree = match backend.trees.get(&id) {
        Some(state) => state.tree,
        None => return,
    };
    if tree.is_null() {
        return;
    }
    let index = rsf_gtk_tree_view_column_index(tree, column);
    if index >= 0 {
        backend.fire_event(id, Event::HeaderClicked(index as usize));
    }
}

pub(crate) fn forget(backend: &mut Gtk3Backend, id: EltId) {
    backend.trees.remove(&id);
}
