//! `<Table>` — a native `GtkTreeView` with a `GtkListStore`, inside a scrolled
//! window, plus a clipped `RsfFixed` overlay for native cell widgets.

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


pub(crate) struct TableState {
    pub box_: *mut GtkWidget,
    pub scrolled: *mut GtkWidget,
    pub tree: *mut GtkWidget,
    pub clip: *mut GtkWidget,
    pub model: *mut c_void,
    pub columns: Vec<ColumnSpec>,
    pub model_cols: usize,
    pub rows: Vec<Vec<String>>,
    pub row_count: usize,
    pub row_heights: Vec<i32>,
    pub default_row_height: i32,
    pub header: bool,
    pub show_grid: bool,
    pub wrap: bool,
    pub no_selection: bool,
    pub scrollbar: bool,
    pub refit: Option<(i32, Vec<ColumnSpec>)>,
}

impl TableState {
    fn default_height() -> i32 {
        24
    }
}

pub(crate) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let box_ = rsf_table_box_new();
    let scrolled = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
    gtk_scrolled_window_set_overlay_scrolling(scrolled, 0);
    gtk_scrolled_window_set_policy(scrolled, GTK_POLICY_AUTOMATIC, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_shadow_type(scrolled, GTK_SHADOW_ETCHED_IN);

    let store = rsf_gtk_table_list_store_new(1);
    let tree = gtk_tree_view_new_with_model(store);
    if !store.is_null() {
        g_object_unref(store);
    }
    rsf_gtk_tree_view_init(tree);
    rsf_gtk_tree_view_set_selection_mode(tree, 1);
    gtk_widget_set_can_focus(tree, 1);
    gtk_container_add(scrolled, tree);

    let clip = rsf_clip_fixed_new();
    rsf_table_box_set_children(box_, scrolled, clip);

    backend.tables.insert(
        id,
        TableState {
            box_,
            scrolled,
            tree,
            clip,
            model: store,
            columns: Vec::new(),
            model_cols: 1,
            rows: Vec::new(),
            row_count: 0,
            row_heights: Vec::new(),
            default_row_height: TableState::default_height(),
            header: true,
            show_grid: true,
            wrap: true,
            no_selection: false,
            scrollbar: true,
            refit: None,
        },
    );

    callbacks::connect_table_selection(tree, self_ptr, id);
    callbacks::connect_table_button(tree, self_ptr, id);
    callbacks::connect_table_size(tree, self_ptr, id);
    callbacks::connect_table_overlay_button(clip, self_ptr, id);
    if let Some(hadj) = {
        let p = gtk_scrolled_window_get_hadjustment(scrolled);
        if p.is_null() { None } else { Some(p) }
    } {
        callbacks::connect_table_adjustment(hadj, self_ptr, id);
    }
    if let Some(vadj) = {
        let p = gtk_scrolled_window_get_vadjustment(scrolled);
        if p.is_null() { None } else { Some(p) }
    } {
        callbacks::connect_table_adjustment(vadj, self_ptr, id);
    }
    box_
}

unsafe fn connect_header_columns(backend: *mut Gtk3Backend, id: EltId, tree: *mut GtkWidget, count: usize) {
    for i in 0..count {
        let column = rsf_gtk_tree_view_get_column(tree, i as c_int);
        if !column.is_null() {
            callbacks::connect_header_clicked(column, backend, id);
        }
    }
}

unsafe fn refresh_column_headers(backend: &mut Gtk3Backend, id: EltId) {
    let (tree, count) = match backend.tables.get(&id) {
        Some(state) => (state.tree, state.columns.len()),
        None => return,
    };
    connect_header_columns(backend as *mut Gtk3Backend, id, tree, count);
}

unsafe fn rebuild_columns(backend: &mut Gtk3Backend, id: EltId, specs: Vec<ColumnSpec>) {
    let (tree, box_, clip) = match backend.tables.get(&id) {
        Some(state) => (state.tree, state.box_, state.clip),
        None => return,
    };
    let _ = (box_, clip);
    let model_cols = specs.len().max(1);
    let new_store = rsf_gtk_table_list_store_new(model_cols as c_int);
    rsf_gtk_tree_view_set_model(tree, new_store);
    if !new_store.is_null() {
        g_object_unref(new_store);
    }
    rsf_gtk_tree_view_clear_columns(tree);
    for (i, spec) in specs.iter().enumerate() {
        let title = support::cstring(&spec.title);
        rsf_gtk_tree_view_add_column(
            tree,
            i as c_int,
            model_cols as c_int,
            title.as_ptr(),
            spec.align_x,
        );
    }
    if let Some(state) = backend.tables.get_mut(&id) {
        state.columns = specs;
        state.model_cols = model_cols;
        state.model = new_store;
        state.refit = None;
    }
    refresh_column_headers(backend, id);
    // Rebuild rows for the new model schema.
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    rebuild_rows(backend, id);
    backend.suppress_echo = prev;
    refit_columns(backend, id);
    update_cells(backend, id);
}

unsafe fn prepare_rows_for_state(
    backend: &Gtk3Backend,
    id: EltId,
) -> Option<(Vec<cell_model::PreparedRow>, Vec<i32>)> {
    let state = backend.tables.get(&id)?;
    let (fg, bg) = backend
        .colors
        .get(&id)
        .copied()
        .unwrap_or((Color::Inherit, Color::Inherit));
    let mut prepared = cell_model::prepare_rows(
        &state.rows,
        &state.columns,
        fg,
        bg,
        state.default_row_height,
        false,
    );
    let heights: Vec<i32> = prepared.iter().map(|row| row.row_height).collect();
    let _ = &mut prepared;
    Some((prepared, heights))
}

unsafe fn save_scroll(scrolled: *mut GtkWidget) -> (f64, f64) {
    if scrolled.is_null() {
        return (0.0, 0.0);
    }
    let hadj = gtk_scrolled_window_get_hadjustment(scrolled);
    let vadj = gtk_scrolled_window_get_vadjustment(scrolled);
    let h = if hadj.is_null() { 0.0 } else { gtk_adjustment_get_value(hadj) };
    let v = if vadj.is_null() { 0.0 } else { gtk_adjustment_get_value(vadj) };
    (h, v)
}

unsafe fn restore_scroll(scrolled: *mut GtkWidget, saved: (f64, f64)) {
    if scrolled.is_null() {
        return;
    }
    let hadj = gtk_scrolled_window_get_hadjustment(scrolled);
    let vadj = gtk_scrolled_window_get_vadjustment(scrolled);
    if !hadj.is_null() {
        gtk_adjustment_set_value(hadj, saved.0);
    }
    if !vadj.is_null() {
        gtk_adjustment_set_value(vadj, saved.1);
    }
}

/// Rebuild the native list store from prepared rows, preserving selection and
/// scroll position as closely as the new model allows.
unsafe fn rebuild_rows_from_prepared(
    backend: &mut Gtk3Backend,
    id: EltId,
    prepared: &mut Vec<cell_model::PreparedRow>,
    heights: Vec<i32>,
) {
    let (model, tree, scrolled, model_cols, clip) = match backend.tables.get(&id) {
        Some(state) => (
            state.model,
            state.tree,
            state.scrolled,
            state.model_cols,
            state.clip,
        ),
        None => return,
    };
    let _ = (tree, clip);
    if model.is_null() {
        return;
    }
    let saved_scroll = save_scroll(scrolled);
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    rsf_gtk_table_list_store_clear(model);
    for (row_index, row) in prepared.iter_mut().enumerate() {
        rsf_gtk_table_list_store_append(
            model,
            model_cols as c_int,
            row.cells.as_ptr(),
            row.cells.len() as c_int,
            row.row_height,
            row_index as c_int,
        );
        row.free_icons();
    }
    let selection = backend.selections.get(&id).cloned().unwrap_or_default();
    let rows_len = prepared.len();
    let valid: Vec<c_int> = selection
        .into_iter()
        .filter(|&r| r < rows_len)
        .map(|r| r as c_int)
        .collect();
    if let Some(state) = backend.tables.get_mut(&id) {
        state.row_count = rows_len;
        state.row_heights = heights;
        rsf_gtk_tree_view_select_rows(state.tree, valid.as_ptr(), valid.len() as c_int);
    }
    backend.suppress_echo = prev;
    refit_columns(backend, id);
    restore_scroll(scrolled, saved_scroll);
    update_cells(backend, id);
}

unsafe fn rebuild_rows(backend: &mut Gtk3Backend, id: EltId) {
    let Some((mut prepared, heights)) = prepare_rows_for_state(backend, id) else {
        return;
    };
    rebuild_rows_from_prepared(backend, id, &mut prepared, heights);
}

/// Update the model as a delta when the schema is unchanged and every
/// overlapping row keeps its row height: existing rows are mutated in place,
/// extra rows are appended and removed rows are trimmed from the tail. This
/// keeps GTK's selection/scroll adjustments untouched and avoids any flicker.
unsafe fn mutate_rows_delta(
    backend: &mut Gtk3Backend,
    id: EltId,
    prepared: &mut Vec<cell_model::PreparedRow>,
    heights: Vec<i32>,
) -> bool {
    let (model, model_cols, can_delta, old_count) = match backend.tables.get(&id) {
        Some(state) => {
            let overlap = state.row_heights.len().min(prepared.len());
            let can_delta = !state.columns.is_empty()
                && !state.model.is_null()
                && state.row_heights.len() == state.row_count
                && (0..overlap).all(|i| state.row_heights[i] == heights[i]);
            (state.model, state.model_cols, can_delta, state.row_heights.len())
        }
        None => return false,
    };
    if !can_delta || model.is_null() {
        return false;
    }
    let new_count = prepared.len();
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    let common = old_count.min(new_count);
    for (row_index, row) in prepared.iter_mut().enumerate().take(common) {
        rsf_gtk_table_list_store_update_row(
            model,
            model_cols as c_int,
            row_index as c_int,
            row.cells.as_ptr(),
            row.cells.len() as c_int,
            row.row_height,
            row_index as c_int,
        );
        row.free_icons();
    }
    if new_count > old_count {
        for (row_index, row) in prepared.iter_mut().enumerate().skip(old_count) {
            rsf_gtk_table_list_store_append(
                model,
                model_cols as c_int,
                row.cells.as_ptr(),
                row.cells.len() as c_int,
                row.row_height,
                row_index as c_int,
            );
            row.free_icons();
        }
    } else if new_count < old_count {
        rsf_gtk_table_list_store_trim(model, new_count as c_int);
    }
    let selection = backend.selections.get(&id).cloned().unwrap_or_default();
    let old_sel_len = selection.len();
    let valid: Vec<usize> = selection
        .into_iter()
        .filter(|&r| r < new_count)
        .collect();
    if valid.len() != old_sel_len {
        backend.selections.insert(id, valid);
    }
    if let Some(state) = backend.tables.get_mut(&id) {
        state.row_count = new_count;
        state.row_heights = heights;
    }
    backend.suppress_echo = prev;
    if new_count != old_count {
        refit_columns(backend, id);
    }
    update_cells(backend, id);
    true
}

unsafe fn sync_rows(backend: &mut Gtk3Backend, id: EltId, prefer_in_place: bool) {
    let Some((mut prepared, heights)) = prepare_rows_for_state(backend, id) else {
        return;
    };
    if prefer_in_place {
        if mutate_rows_delta(backend, id, &mut prepared, heights.clone()) {
            return;
        }
    }
    rebuild_rows_from_prepared(backend, id, &mut prepared, heights);
}

fn column_min_widths(specs: &[ColumnSpec]) -> Vec<i32> {
    let theme = crate::theme::cached_shared();
    specs
        .iter()
        .map(|spec| {
            if spec.title.trim().is_empty() {
                12
            } else {
                let (text_w, _) = support::measure_text(&theme.ui_font, &spec.title);
                (text_w + 18).max(28)
            }
        })
        .collect()
}

pub(crate) unsafe fn refit_columns(backend: &mut Gtk3Backend, id: EltId) {
    let (tree, scrolled, specs, wrap, last_refit) = match backend.tables.get(&id) {
        Some(state) => (
            state.tree,
            state.scrolled,
            state.columns.clone(),
            state.wrap,
            state.refit.clone(),
        ),
        None => return,
    };
    if tree.is_null() || specs.is_empty() {
        if let Some(state) = backend.tables.get_mut(&id) {
            state.refit = Some((0, specs.clone()));
        }
        return;
    }
    // Use the scrolled window's actual content width (minus border/padding and
    // an imminent or visible vertical scrollbar) rather than the tree view's
    // possibly-still-old allocation. Otherwise adding rows can make columns
    // sum to the pre-scrollbar width and trigger a spurious horizontal bar.
    let mut usable = rsf_gtk_table_viewport_width(scrolled, tree);
    if usable < 8 {
        usable = gtk_widget_get_allocated_width(tree);
    }
    if usable < 8 {
        usable = gtk_widget_get_allocated_width(scrolled);
    }
    if usable < 8 {
        return;
    }
    if let Some((w, ref_specs)) = last_refit {
        if w == usable && ref_specs == specs {
            return;
        }
    }
    let mins = column_min_widths(&specs);
    let widths = cell_model::fit_columns_min(&specs, usable, &mins);
    for (i, width) in widths.iter().enumerate() {
        rsf_gtk_tree_view_set_column_width(
            tree,
            i as c_int,
            *width,
            if wrap { 1 } else { 0 },
        );
    }
    if let Some(state) = backend.tables.get_mut(&id) {
        state.refit = Some((usable, specs));
    }
    update_cells(backend, id);
}

unsafe fn reparent_cell(backend: &mut Gtk3Backend, table: EltId, child: EltId) {
    let Some((clip, box_)) = backend.tables.get(&table).map(|s| (s.clip, s.box_)) else {
        return;
    };
    if clip.is_null() {
        return;
    }
    let Some(&child_widget) = backend.widgets.get(&child) else {
        return;
    };
    if child_widget.is_null() {
        return;
    }
    let parent = gtk_widget_get_parent(child_widget);
    if parent != clip {
        rsf_gtk_reparent_fixed(parent, clip, child_widget);
    }
    // Label-like and progress cell widgets stand in for painted table text, so
    // let pointer events fall through to the table; interactive widgets keep
    // their own input handling.
    rsf_gtk_install_cell_input_guard(child_widget, clip);
    if !box_.is_null() {
        rsf_gtk_install_wheel_forward(child_widget, box_);
    }
    if matches!(
        backend.kinds.get(&child),
        Some(
            crate::tree::WidgetKind::Text
                | crate::tree::WidgetKind::Image
                | crate::tree::WidgetKind::ProgressBar
                | crate::tree::WidgetKind::Spacer
                | crate::tree::WidgetKind::HLine
                | crate::tree::WidgetKind::VLine
        )
    ) {
        rsf_gtk_make_input_transparent(child_widget);
    }
}

/// Apply selection-aware colors to a native cell widget without touching the
/// stored explicit colors: a selected row gets the same highlight/contrast
/// pair as the tree-painted cells, while deselection restores the widget's
/// declared fg/bg.
unsafe fn apply_cell_selection_colors(
    backend: &Gtk3Backend,
    child: EltId,
    child_widget: *mut GtkWidget,
    selected: bool,
    selection_bg: Color,
    selection_fg: Color,
) {
    use crate::tree::WidgetKind;
    let Some(&kind) = backend.kinds.get(&child) else {
        return;
    };
    let touches = matches!(
        kind,
        WidgetKind::Text
            | WidgetKind::Image
            | WidgetKind::Hyperlink
            | WidgetKind::CheckBox
            | WidgetKind::RadioButton
            | WidgetKind::ProgressBar
    );
    if !touches {
        return;
    }
    if selected {
        match kind {
            WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink => {
                support::set_label_fg(child_widget, selection_fg);
                support::set_widget_colors(child_widget, Color::Inherit, selection_bg);
            }
            WidgetKind::CheckBox | WidgetKind::RadioButton | WidgetKind::ProgressBar => {
                support::set_widget_colors(child_widget, selection_fg, selection_bg);
            }
            _ => {}
        }
    } else {
        let (fg, bg) = backend
            .colors
            .get(&child)
            .copied()
            .unwrap_or((Color::Inherit, Color::Inherit));
        let resolved_fg = support::effective_fg(fg, bg);
        match kind {
            WidgetKind::Text => {
                support::set_label_fg(child_widget, resolved_fg);
                support::set_widget_colors(child_widget, Color::Inherit, bg);
            }
            WidgetKind::Image | WidgetKind::Hyperlink => {
                support::set_label_fg(child_widget, resolved_fg);
                support::set_widget_colors(child_widget, Color::Inherit, bg);
            }
            WidgetKind::CheckBox | WidgetKind::RadioButton | WidgetKind::ProgressBar => {
                support::set_widget_colors(child_widget, resolved_fg, bg);
            }
            _ => {}
        }
    }
}

pub(crate) unsafe fn set_cell(
    backend: &mut Gtk3Backend,
    table: EltId,
    child: EltId,
    row: usize,
    column: usize,
) {
    backend.table_cells.insert(child, (table, row, column));
    reparent_cell(backend, table, child);
    update_cells(backend, table);
}

pub(crate) unsafe fn update_cells(backend: &mut Gtk3Backend, table: EltId) {
    let info = match backend.tables.get(&table) {
        Some(state) => (
            state.box_,
            state.scrolled,
            state.tree,
            state.clip,
            state.row_count,
            state.columns.len(),
            state.no_selection,
        ),
        None => return,
    };
    let (box_, scrolled, tree, clip, row_count, column_count, no_selection) = info;
    if box_.is_null() || tree.is_null() || clip.is_null() {
        return;
    }
    let cells: Vec<(EltId, usize, usize)> = backend
        .table_cells
        .iter()
        .filter(|(_, (owner, _, _))| *owner == table)
        .map(|(&child, &(_, row, col))| (child, row, col))
        .collect();
    if cells.is_empty() {
        gtk_widget_hide(clip);
        return;
    }
    let selected_rows: Vec<usize> = if no_selection {
        Vec::new()
    } else {
        backend.selections.get(&table).cloned().unwrap_or_default()
    };
    let theme = crate::theme::cached_shared();
    let selection_bg = theme.palette.selection;
    let selection_fg = support::selection_fg_color();
    // Position the clipped overlay over the treeview's visible content area
    // (below the header, inside the scrollbars).
    let mut tx = 0;
    let mut ty = 0;
    gtk_widget_translate_coordinates(tree, box_, 0, 0, &mut tx, &mut ty);
    let (mut vx, mut vy, mut vw, mut vh) = (0, 0, 0, 0);
    rsf_gtk_tree_view_visible_content_rect(tree, &mut vx, &mut vy, &mut vw, &mut vh);
    let clip_x = tx + vx;
    let clip_y = ty + vy;
    if vw > 0 && vh > 0 {
        rsf_table_box_set_clip(box_, clip_x, clip_y, vw, vh);
        if gtk_widget_get_visible(clip) == 0 {
            gtk_widget_show(clip);
        }
    } else {
        gtk_widget_hide(clip);
    }
    for (child, row, column) in cells {
        let Some(&child_widget) = backend.widgets.get(&child) else {
            continue;
        };
        if child_widget.is_null() {
            continue;
        }
        let valid = row < row_count && column < column_count && vw > 0 && vh > 0;
        if !valid {
            gtk_widget_hide(child_widget);
            continue;
        }
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        if rsf_gtk_table_cell_rect(
            tree,
            scrolled,
            row as c_int,
            column as c_int,
            &mut x,
            &mut y,
            &mut w,
            &mut h,
        ) == 0
            || w <= 0
            || h <= 0
        {
            gtk_widget_hide(child_widget);
            continue;
        }
        let visible_in_viewport =
            y + h > 0 && y < vh && x + w > 0 && x < vw;
        if !visible_in_viewport {
            gtk_widget_hide(child_widget);
            continue;
        }
        let pad = if matches!(
            backend.kinds.get(&child),
            Some(
                crate::tree::WidgetKind::Text
                    | crate::tree::WidgetKind::Image
                    | crate::tree::WidgetKind::Hyperlink
            )
        ) {
            4
        } else {
            0
        };
        let px = x + pad;
        let py = y + pad;
        let pw = (w - 2 * pad).max(1);
        let ph = (h - 2 * pad).max(1);
        rsf_fixed_place(clip, child_widget, px, py, pw, ph);
        let prop_visible = backend.visible_flags.get(&child).copied().unwrap_or(true);
        let collapsed = backend.collapsed.get(&child).copied().unwrap_or(false);
        if prop_visible && !collapsed {
            let selected = selected_rows.contains(&row);
            apply_cell_selection_colors(
                backend,
                child,
                child_widget,
                selected,
                selection_bg,
                selection_fg,
            );
            gtk_widget_show(child_widget);
            gtk_widget_queue_draw(child_widget);
        } else {
            gtk_widget_hide(child_widget);
        }
    }
    if !clip.is_null() {
        gtk_widget_queue_draw(clip);
    }
}

unsafe fn style_rows(backend: &mut Gtk3Backend, id: EltId) {
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    sync_rows(backend, id, true);
    backend.suppress_echo = prev;
}

pub(crate) unsafe fn refresh_colors(backend: &mut Gtk3Backend, id: EltId) {
    style_rows(backend, id);
}

unsafe fn set_selection(backend: &mut Gtk3Backend, id: EltId, rows: &[usize]) {
    let (tree, row_count) = match backend.tables.get(&id) {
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
    update_cells(backend, id);
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    let _ = widget;
    match (kind, value) {
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let specs = cell_model::parse_columns(columns);
            rebuild_columns(backend, id, specs);
            true
        }
        (PropKind::Tabs, PropValue::Options(labels)) => {
            let rows: Vec<Vec<String>> = labels.iter().map(|l| vec![l.clone()]).collect();
            let specs = cell_model::parse_columns(&rows);
            rebuild_columns(backend, id, specs);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            if let Some(state) = backend.tables.get_mut(&id) {
                state.rows = rows.clone();
            }
            let prev = backend.suppress_echo;
            backend.suppress_echo = true;
            sync_rows(backend, id, true);
            backend.suppress_echo = prev;
            refit_columns(backend, id);
            update_cells(backend, id);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            backend.selections.insert(id, rows.clone());
            set_selection(backend, id, rows);
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            let tree = match backend.tables.get_mut(&id) {
                Some(state) => {
                    state.header = *show;
                    state.tree
                }
                None => return false,
            };
            rsf_gtk_tree_view_set_headers_visible(tree, if *show { 1 } else { 0 });
            update_cells(backend, id);
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            let tree = match backend.tables.get_mut(&id) {
                Some(state) => {
                    state.show_grid = *show;
                    state.tree
                }
                None => return false,
            };
            rsf_gtk_tree_view_set_grid_lines(tree, if *show { 1 } else { 0 });
            true
        }
        (PropKind::WordWrap, PropValue::Bool(wrap)) => {
            let tree = match backend.tables.get_mut(&id) {
                Some(state) => {
                    state.wrap = *wrap;
                    state.refit = None;
                    state.tree
                }
                None => return false,
            };
            rsf_gtk_tree_view_set_word_wrap(tree, if *wrap { 1 } else { 0 });
            refit_columns(backend, id);
            update_cells(backend, id);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let h = (*height).clamp(1, i32::MAX as i64) as i32;
            if let Some(state) = backend.tables.get_mut(&id) {
                state.default_row_height = h;
            }
            let prev = backend.suppress_echo;
            backend.suppress_echo = true;
            rebuild_rows(backend, id);
            backend.suppress_echo = prev;
            update_cells(backend, id);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            let tree = match backend.tables.get_mut(&id) {
                Some(state) => {
                    state.no_selection = *no_selection;
                    state.tree
                }
                None => return false,
            };
            rsf_gtk_tree_view_set_selection_mode(tree, if *no_selection { 0 } else { 1 });
            if *no_selection {
                // Clear both GTK's selection and the stored rows so overlay
                // cell widgets drop their stale selection highlight.
                backend.selections.remove(&id);
                let prev = backend.suppress_echo;
                backend.suppress_echo = true;
                rsf_gtk_tree_view_select_rows(tree, ptr::null(), 0);
                backend.suppress_echo = prev;
                update_cells(backend, id);
            }
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            let scrolled = match backend.tables.get_mut(&id) {
                Some(state) => {
                    state.scrollbar = *show;
                    state.refit = None;
                    state.scrolled
                }
                None => return false,
            };
            gtk_scrolled_window_set_policy(
                scrolled,
                GTK_POLICY_AUTOMATIC,
                if *show { GTK_POLICY_AUTOMATIC } else { GTK_POLICY_NEVER },
            );
            refit_columns(backend, id);
            update_cells(backend, id);
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_size_allocate(backend: &mut Gtk3Backend, id: EltId) {
    refit_columns(backend, id);
    update_cells(backend, id);
}

pub(crate) unsafe fn on_scroll(backend: &mut Gtk3Backend, id: EltId) {
    refit_columns(backend, id);
    update_cells(backend, id);
}

/// Select `row` and emit its `SelectionChanged` write-back before a row-click
/// callback runs. Returns after the model update, so `onrowclick` callbacks
/// reading the selection field see the clicked row immediately.
unsafe fn select_row_before_click(
    backend: &mut Gtk3Backend,
    id: EltId,
    row: usize,
    set_cursor: bool,
) {
    let (tree, no_selection) = match backend.tables.get(&id) {
        Some(state) => (state.tree, state.no_selection),
        None => return,
    };
    if tree.is_null() {
        return;
    }
    if no_selection {
        if set_cursor {
            let prev = backend.suppress_echo;
            backend.suppress_echo = true;
            rsf_gtk_tree_view_set_cursor_row(tree, row as c_int);
            backend.suppress_echo = prev;
        }
        return;
    }
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    let path = [row as c_int];
    rsf_gtk_tree_view_select_rows(tree, path.as_ptr(), 1);
    if set_cursor {
        rsf_gtk_tree_view_set_cursor_row(tree, row as c_int);
    }
    backend.suppress_echo = prev;
    let changed = backend
        .selections
        .get(&id)
        .map_or(true, |selected| selected.as_slice() != [row]);
    backend.selections.insert(id, vec![row]);
    update_cells(backend, id);
    if changed {
        backend.fire_event(id, Event::SelectionChanged(vec![row]));
    }
}

/// Clear the table selection for a click in empty viewport space, following
/// the same suppressed-selection then write-back ordering as row clicks.
unsafe fn clear_selection_on_empty_click(backend: &mut Gtk3Backend, id: EltId) {
    let (tree, no_selection) = match backend.tables.get(&id) {
        Some(state) => (state.tree, state.no_selection),
        None => return,
    };
    if tree.is_null() || no_selection {
        return;
    }
    let changed = backend
        .selections
        .get(&id)
        .map_or(false, |selected| !selected.is_empty());
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    rsf_gtk_tree_view_select_rows(tree, ptr::null(), 0);
    backend.suppress_echo = prev;
    backend.selections.insert(id, Vec::new());
    update_cells(backend, id);
    if changed {
        backend.fire_event(id, Event::SelectionChanged(Vec::new()));
    }
}

pub(crate) unsafe fn on_selection_changed(backend: &mut Gtk3Backend, id: EltId) {
    if backend.suppress_echo || backend.dropping {
        return;
    }
    let tree = match backend.tables.get(&id) {
        Some(state) => state.tree,
        None => return,
    };
    if tree.is_null() {
        return;
    }
    let mut rows = [0 as c_int; 64];
    let count = rsf_gtk_tree_view_selected_rows(tree, rows.as_mut_ptr(), rows.len() as c_int);
    if count <= 0 {
        return;
    }
    let selected: Vec<usize> = rows[..(count as usize).min(rows.len())]
        .iter()
        .filter(|&&r| r >= 0)
        .map(|&r| r as usize)
        .collect();
    if selected.is_empty() {
        return;
    }
    let single = vec![selected[0]];
    backend.selections.insert(id, single.clone());
    update_cells(backend, id);
    backend.fire_event(id, Event::SelectionChanged(single));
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
    let tree = match backend.tables.get(&id) {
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
        select_row_before_click(backend, id, row as usize, false);
        if clicks >= 2 {
            backend.fire_event(id, Event::RowDoubleClicked(row as usize));
        } else {
            backend.fire_event(id, Event::RowClicked(row as usize));
        }
    }
    false
}

pub(crate) unsafe fn on_overlay_button_press(
    backend: &mut Gtk3Backend,
    id: EltId,
    event: *const c_void,
) -> bool {
    if backend.suppress_echo || backend.dropping {
        return false;
    }
    let (tree, row_count) = match backend.tables.get(&id) {
        Some(state) => (state.tree, state.row_count),
        None => return false,
    };
    if tree.is_null() {
        return false;
    }
    let mut x = 0;
    let mut y = 0;
    if rsf_gtk_table_event_coords(tree, event, &mut x, &mut y) == 0 {
        return false;
    }
    let mut button = 0;
    let _ = rsf_event_button(event, ptr::null_mut(), ptr::null_mut(), &mut button);
    let clicks = rsf_event_button_click_count(event);
    let mut row = -1;
    let mut col = -1;
    let hit = rsf_gtk_tree_view_hit_test(tree, x, y, &mut row, &mut col) != 0
        && row >= 0
        && (row as usize) < row_count;
    // The overlay is a separate GdkWindow above the GtkTreeView, so the
    // native view never sees this press. Forward focus (and, for left clicks,
    // the cursor/selection handling) so keyboard navigation continues to work.
    gtk_widget_grab_focus(tree);
    if button == 3 {
        backend.fire_event(
            id,
            Event::ContextMenuRequest {
                row: if hit { Some(row as usize) } else { None },
                x: Some(x),
                y: Some(y),
            },
        );
        return true;
    }
    if button == 1 {
        if hit {
            select_row_before_click(backend, id, row as usize, true);
            if clicks >= 2 {
                backend.fire_event(id, Event::RowDoubleClicked(row as usize));
            } else {
                backend.fire_event(id, Event::RowClicked(row as usize));
            }
        } else {
            clear_selection_on_empty_click(backend, id);
        }
        return true;
    }
    false
}

pub(crate) unsafe fn on_header_clicked(backend: &mut Gtk3Backend, id: EltId, column: *mut c_void) {
    if backend.dropping {
        return;
    }
    let tree = match backend.tables.get(&id) {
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

/// Clean up table state and detach owned cell widgets before the native widget
/// is destroyed. If `id` is a cell widget, only its mapping is removed.
pub(crate) fn forget(backend: &mut Gtk3Backend, id: EltId) {
    if let Some(state) = backend.tables.remove(&id) {
        let children: Vec<EltId> = backend
            .table_cells
            .iter()
            .filter(|(_, (owner, _, _))| *owner == id)
            .map(|(&child, _)| child)
            .collect();
        for child in children {
            // The clip fixed container is about to be destroyed by GTK; forget
            // the child's raw widget pointer first so later Destroy updates do
            // not touch freed memory.
            backend.widgets.remove(&child);
        }
        backend.table_cells.retain(|_, (owner, _, _)| *owner != id);
        let _ = state;
    } else if let Some((owner, _, _)) = backend.table_cells.remove(&id) {
        if backend.tables.contains_key(&owner) {
            unsafe { update_cells(backend, owner) };
        }
    }
}

pub(crate) unsafe fn attach_pending_cell(backend: &mut Gtk3Backend, child: EltId) {
    if let Some(&(table, _, _)) = backend.table_cells.get(&child) {
        if backend.tables.contains_key(&table) {
            reparent_cell(backend, table, child);
            update_cells(backend, table);
        }
    }
}


/// Whether a node is a native widget mounted in a table cell.
pub(crate) fn is_cell_child(backend: &Gtk3Backend, id: EltId) -> bool {
    backend.table_cells.contains_key(&id)
}
