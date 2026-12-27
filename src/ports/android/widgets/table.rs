//! Native `<Table>` port: rendering is a single pixel-coordinate display list
//! per repaint (`GridCanvas`), while native cell widgets live in clipping
//! `FrameLayout` hosts translated with the scroll offsets.

use super::super::android_api as api;
use super::super::bridge;
use super::super::jni_support::*;
use super::super::support::{self, guard_if, guard_some, if_some, when};
use super::super::AndroidBackend;
use super::grid::{self, CellMarkup, GridBase, ALIGN_LEFT, MAX_GRID_COLUMNS};
use super::grid_core::{self, GridCore};
use super::grid_canvas::GridCanvas;
use crate::tree::{EltId, Event, WidgetKind};
use crate::types::{PropKind, PropValue};
use jni::objects::{GlobalRef, JValue};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

#[derive(Clone, Debug)]
pub(in crate::ports::android) struct ColumnSpec {
    pub title: String,
    pub weight: i32,
    pub width: i32,
    pub align: i32,
}

impl Default for ColumnSpec {
    fn default() -> Self { Self { title: String::new(), weight: 1, width: 0, align: ALIGN_LEFT, } }
}

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::ports::android) struct RowBounds {
    pub top: i32,
    pub height: i32,
}

pub(in crate::ports::android) struct CellWidget {
    pub child_id: EltId,
    pub host: GlobalRef,
    pub row: i32,
    pub column: i32,
    pub last_visible: bool,
    pub last_geom: (i32, i32, i32, i32),
    pub last_tx: i32,
    pub last_ty: i32,
}

pub(in crate::ports::android) struct State {
    pub core: GridCore,
    pub columns: Vec<ColumnSpec>,
    pub display_columns: Vec<ColumnSpec>,
    pub parsed_rows: Vec<Vec<CellMarkup>>,
    pub selection: Vec<usize>,
    pub row_bounds: Vec<RowBounds>,
    pub row_height_overrides: HashMap<usize, i32>,
    pub cell_widgets: HashMap<EltId, CellWidget>,
    pub pending_cells: HashMap<EltId, (i32, i32)>,
    pub word_wrap: bool,
    pub cell_layer: GlobalRef,
    pub cell_layer_geom: (i32, i32, i32, i32),
}

impl State {
    fn new(base: GridBase, cell_layer: GlobalRef) -> Self {
        Self {
            core: GridCore::new(base, true), columns: Vec::new(), display_columns: Vec::new(), parsed_rows: Vec::new(),
            selection: Vec::new(), row_bounds: Vec::new(), row_height_overrides: HashMap::new(),
            cell_widgets: HashMap::new(), pending_cells: HashMap::new(), word_wrap: true, cell_layer,
            cell_layer_geom: (i32::MIN, i32::MIN, 0, 0),
        }
    }
}

grid_core::grid_lifecycle!(tables);

pub(super) fn create(backend: &mut AndroidBackend, id: EltId, handle: u64, parent_handle: Option<u64>) -> bool {
    guard_some!(host = backend.host.clone());
    let window_handle = backend.window_of.get(&id).and_then(|w| backend.id_to_handle.get(w).copied()).unwrap_or(0);
    guard_some!(base = grid::create_grid_base(backend, handle, parent_handle, window_handle, "Table"));
    guard_some!(root = host.view_ref(handle));
    let layer_result = host.call_ui(move |env, host| {
        let layer = api::clipped_frame(env, host)?;
        api::add_frame_origin(env, &root, &layer)?;
        global_ref(env, &layer)
    });
    let Ok(cell_layer) = layer_result else {
        support::log_error(&format!("table cell layer creation failed for handle {handle}"));
        return false;
    };
    backend.tables.insert(id, State::new(base, cell_layer));
    true
}





pub(super) fn is_cell_descendant(backend: &AndroidBackend, id: EltId) -> bool {
    let mut current = backend.widget_parents.get(&id).copied().flatten();
    while let Some(parent) = current {
        guard_if!(backend.kinds.get(&parent) == Some(&WidgetKind::Table), true);
        current = backend.widget_parents.get(&parent).copied().flatten();
    }
    false
}



pub(in crate::ports::android) fn adopt_cell_child(backend: &mut AndroidBackend, table_id: EltId, child_id: EltId,
    child_handle: u64) {
    guard_some!(host = backend.host.clone());
    guard_some!(child_view = host.view_ref(child_handle));
    guard_some!(cell_layer = backend.tables.get(&table_id).map(|s| s.cell_layer.clone()));
    let child_view_for_ui = child_view.clone();
    let result = host.call_ui(move |env, host| {
        let cell_host = api::clipped_frame(env, host)?;
        api::add_frame_origin(env, &cell_layer, &cell_host)?;
        api::remove_from_parent(env, &child_view_for_ui)?;
        api::add_frame(env, &cell_host, &child_view_for_ui, -1, -1)?;
        api::set_visibility(env, &cell_host, api::VIEW_INVISIBLE)?;
        global_ref(env, &cell_host)
    });
    let Ok(cell_host) = result else {
        support::log_error(&format!("table cell host creation failed for child {child_handle}"));
        return;
    };
    guard_some!(state = backend.tables.get_mut(&table_id));
    let mut row = -1;
    let mut column = -1;
    if let Some((r, c)) = state.pending_cells.remove(&child_id) {
        row = r;
        column = c;
    }
    clear_occupant(state, child_id, row, column);
    state.cell_widgets.insert(child_id, CellWidget {
            child_id, host: cell_host, row, column, last_visible: false, last_geom: (i32::MIN, i32::MIN, 0, 0),
            last_tx: 0, last_ty: 0,
        });
    when!(row >= 0 && column >= 0, relayout(backend, table_id););
}

pub(super) fn remove_cell_child(backend: &mut AndroidBackend, child_id: EltId) -> bool {
    let Some(table_id) = backend.tables.iter().find_map(|(id, s)| s.cell_widgets.contains_key(&child_id).then_some(*id))
    else {
        let mut removed_pending = false;
        for state in backend.tables.values_mut() {
            when!(state.pending_cells.remove(&child_id).is_some(), removed_pending = true;);
        }
        return removed_pending;
    };
    guard_some!(host_ref = backend.tables.get_mut(&table_id).and_then(|s| s.cell_widgets.remove(&child_id)));
    if let Some(host) = backend.host.clone() {
        let _ = host.post_ui(move |env, _host| {
            let _ = api::remove_from_parent(env, &host_ref.host);
            Ok(())
        });
    }
    relayout(backend, table_id);
    true
}

fn clear_occupant(state: &mut State, child_id: EltId, row: i32, column: i32) {
    guard_if!(row < 0 || column < 0);
    for cell in state.cell_widgets.values_mut() {
        if cell.child_id != child_id && cell.row == row && cell.column == column {
            cell.row = -1;
            cell.column = -1;
        }
    }
}

pub(in crate::ports::android) fn set_cell(backend: &mut AndroidBackend, table: EltId, child: EltId, _table_handle: u64,
    _child_handle: u64, row: i32, column: i32) {
    guard_if!(row < 0 || column < 0);
    if column as usize >= MAX_GRID_COLUMNS {
        support::log_warn(&format!("ignoring unreasonable table SetCell column {column}"));
        return;
    }
    guard_some!(state = backend.tables.get_mut(&table));
    if !state.cell_widgets.contains_key(&child) {
        state.pending_cells.insert(child, (row, column));
        return;
    }
    clear_occupant(state, child, row, column);
    let hidden_hosts: Vec<GlobalRef> = state.cell_widgets.values()
        .filter(|cell| cell.child_id != child && cell.row == -1 && cell.column == -1).map(|cell| cell.host.clone())
        .collect();
    if let Some(cell) = state.cell_widgets.get_mut(&child) {
        cell.row = row;
        cell.column = column;
    }
    if !hidden_hosts.is_empty() {
        if let Some(host) = backend.host.clone() {
            let _ = host.post_ui(move |env, _host| {
                for host in &hidden_hosts {
                    let _ = api::set_visibility(env, host, api::VIEW_INVISIBLE);
                }
                Ok(())
            });
        }
    }
    relayout(backend, table);
}



pub(in crate::ports::android) fn set_enabled(backend: &mut AndroidBackend, id: EltId, enabled: bool) {
    if_some!(state = backend.tables.get_mut(&id), state.core.base.enabled = enabled;);
    update_cell_widgets(backend, id, true);
    redraw(backend, id);
}

pub(in crate::ports::android) fn apply(backend: &mut AndroidBackend, id: EltId, _handle: u64, prop: PropKind,
    value: &PropValue) -> bool {
    let common = backend.tables.get_mut(&id)
        .and_then(|state| grid_core::apply_common_property(&mut state.core, prop, value));
    if let Some(edit) = common {
        match edit {
            grid_core::CommonEdit::Relayout => relayout(backend, id),
            grid_core::CommonEdit::Redraw => redraw(backend, id), grid_core::CommonEdit::RedrawWithCells => {
                update_cell_widgets(backend, id, true);
                redraw(backend, id);
            }
        }
        return true;
    }
    match (prop, value) {
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            guard_some!(state = backend.tables.get_mut(&id));
            state.columns.clear();
            for raw in columns {
                if state.columns.len() >= MAX_GRID_COLUMNS {
                    support::log_warn(&format!("table column metadata truncated at {MAX_GRID_COLUMNS} columns"));
                    break;
                }
                let mut spec = ColumnSpec::default();
                if_some!(title = raw.first(), spec.title = title.clone(););
                if let Some(weight) = raw.get(1) {
                    when!(!weight.trim().is_empty(), spec.weight = weight.trim().parse::<i32>().unwrap_or(1););
                }
                if let Some(width) = raw.get(2) {
                    if !width.trim().is_empty() {
                        let w = width.trim().parse::<i32>().unwrap_or(0);
                        spec.width = if w > 0 { w } else { 0 };
                    }
                }
                if_some!(align = raw.get(3), spec.align = grid::parse_align(Some(align)););
                state.columns.push(spec);
            }
            relayout(backend, id);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            // Cell markup icons are rare; decode PNG bytes when present and
            // prune icons no longer referenced by the current rows.
            let icons = support::collect_markup_icons(rows);
            guard_some!(state = backend.tables.get_mut(&id));
            let mut decoded_icons = HashMap::new();
            for (name, bytes) in icons {
                if_some!(image = decode_icon(bytes), decoded_icons.insert(name, image););
            }
            state.core.base.icons = decoded_icons;
            grid::sync_sent_images_with_icons(&mut state.core.base);
            state.parsed_rows.clear();
            state.row_height_overrides.clear();
            for (row_index, row) in rows.iter().enumerate() {
                let mut parsed_row = Vec::with_capacity(row.len());
                let mut height = None;
                for raw in row {
                    let markup = CellMarkup::parse(raw);
                    when!(markup.rowheight.is_some(), height = markup.rowheight;);
                    parsed_row.push(markup);
                }
                if_some!(height = height, state.row_height_overrides.insert(row_index, height););
                state.parsed_rows.push(parsed_row);
            }
            state.selection.retain(|row| *row < state.parsed_rows.len());
            relayout(backend, id);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            guard_some!(state = backend.tables.get_mut(&id));
            state.selection.clear();
            rows.into_iter().for_each(|&row| { state.selection.push(row); });
            redraw(backend, id);
            true
        }
        (PropKind::WordWrap, PropValue::Bool(wrap)) => {
            guard_some!(state = backend.tables.get_mut(&id));
            state.word_wrap = *wrap;
            redraw(backend, id);
            true
        }
        _ => false,
    }
}

fn decode_icon(bytes: &'static [u8]) -> Option<crate::canvas::RgbaImage> { grid::decode_icon_png(bytes) }

fn effective_columns(state: &State) -> Vec<ColumnSpec> {
    guard_if!(!state.columns.is_empty(), state.columns.clone());
    let mut count = 0usize;
    (&state.parsed_rows).into_iter().for_each(|row| { count = count.max(row.len()); });
    for cell in state.cell_widgets.values() {
        when!(cell.row >= 0 && cell.column >= 0, count = count.max(cell.column as usize + 1););
    }
    guard_if!(count == 0, Vec::new());
    if count > MAX_GRID_COLUMNS {
        support::log_warn(&format!("table synthetic columns capped at {MAX_GRID_COLUMNS} (requested {count})"));
        count = MAX_GRID_COLUMNS;
    }
    vec![ColumnSpec::default(); count]
}

fn weighted_widths(weights: &[i32], usable: i32) -> Vec<i32> {
    let count = weights.len();
    let mut result = vec![0i32; count];
    guard_if!(count == 0 || usable <= 0, result);
    let mut shares: Vec<i64> = weights.iter().map(|w| (*w).max(0) as i64).collect();
    let mut total: i64 = shares.iter().copied().fold(0i64, |a, b| a.saturating_add(b));
    if total == 0 {
        shares.fill(1);
        total = count as i64;
    }
    let mut assigned = 0i64;
    let mut last = -1i32;
    for i in 0..count {
        let product = if shares[i] <= 0 || usable <= 0 {
            0i64
        } else if shares[i] > i64::MAX / usable as i64 {
            i64::MAX
        } else {
            shares[i] * usable as i64
        };
        result[i] = grid_core::sat_nonnegative(product / total);
        assigned = assigned.saturating_add(result[i] as i64);
        when!(shares[i] > 0, last = i as i32;);
    }
    if last >= 0 {
        let extra = grid_core::sat_nonnegative((usable as i64 - assigned).max(0));
        result[last as usize] = grid_core::sat_add(result[last as usize], extra);
    }
    result
}

fn compute_column_widths(specs: &[ColumnSpec], usable: i32, density: f32) -> Vec<i32> {
    let count = specs.len();
    let mut result = vec![0i32; count];
    guard_if!(count == 0 || usable <= 0, result);
    let has_fixed = specs.iter().any(|spec| spec.width > 0);
    if !has_fixed {
        let weights: Vec<i32> = specs.iter().map(|spec| spec.weight).collect();
        return weighted_widths(&weights, usable);
    }
    let mut fixed_total = 0i64;
    let mut flexible = Vec::new();
    for (i, spec) in specs.iter().enumerate() {
        if spec.width > 0 {
            result[i] = grid_core::sat_nonnegative(grid::dp(density, spec.width as f32) as i64);
            fixed_total = fixed_total.saturating_add(result[i] as i64);
        } else {
            flexible.push(i);
        }
    }
    if !flexible.is_empty() {
        let remaining = ((usable as i64) - fixed_total).clamp(0, i32::MAX as i64) as i32;
        if remaining > 0 {
            let weights: Vec<i32> = flexible.iter().map(|&i| specs[i].weight).collect();
            let shares = weighted_widths(&weights, remaining);
            flexible.iter().enumerate().into_iter().for_each(|(idx, &col)| { result[col] = shares[idx]; });
        } else {
            for &col in &flexible {
                result[col] = grid_core::sat_nonnegative(grid::dp(density, 100.0) as i64);
            }
        }
    }
    let total: i64 = result.iter().map(|w| (*w).max(0) as i64).fold(0i64, |a, b| a.saturating_add(b));
    if total <= usable as i64 {
        let extra = grid_core::sat_nonnegative((usable as i64 - total).max(0));
        result[count - 1] = grid_core::sat_add(result[count - 1], extra);
    }
    result
}

fn row_height_px(state: &State, row_index: usize, density: f32) -> i32 {
    guard_if!(let Some(&override_dp) = state.row_height_overrides.get(&row_index), grid_core::sat_nonnegative(grid::dp(density, override_dp as f32) as i64));
    grid_core::sat_round_nonnegative(state.core.row_height_dp as f64 * density as f64)
}

fn relayout(backend: &mut AndroidBackend, id: EltId) {
    let density = backend.density;
    guard_some!(state = backend.tables.get_mut(&id));
    let view_width = state.core.base.width.max(0);
    let view_height = state.core.base.height.max(0);
    let display_columns = effective_columns(state);
    let widths = compute_column_widths(&display_columns, view_width, density);
    let total: i64 = widths.iter().map(|w| (*w).max(0) as i64).fold(0i64, |a, b| a.saturating_add(b));
    let doc_width = grid_core::sat_nonnegative(total.max(view_width as i64));
    let header_height = if state.core.header_visible { grid::dp(density, grid::HEADER_HEIGHT_DP).max(1) } else { 0 };
    let mut row_bounds = Vec::with_capacity(state.parsed_rows.len());
    let mut y = header_height as i64;
    for row in 0..state.parsed_rows.len() {
        let bounds = RowBounds { top: grid_core::sat_nonnegative(y), height: row_height_px(state, row, density), };
        row_bounds.push(bounds);
        y = y.saturating_add(bounds.height as i64);
    }
    let doc_height = grid_core::sat_nonnegative(y.max(view_height as i64));
    state.display_columns = display_columns;
    state.core.widths = widths;
    state.core.doc_width = doc_width;
    state.row_bounds = row_bounds;
    state.core.base.set_grid_content_size(doc_width, doc_height);
    if let Some(host) = backend.host.clone() {
        if_some!(state = backend.tables.get_mut(&id), grid::sync_intercept_scrollable(&host, &mut state.core.base););
    }
    update_cell_widgets(backend, id, true);
    redraw(backend, id);
}

fn column_left(widths: &[i32], column: i32) -> i32 {
    let mut x = 0i64;
    for i in 0..column.max(0) as usize {
        guard_if!(i >= widths.len(), break);
        x = x.saturating_add(widths[i].max(0) as i64);
    }
    grid_core::sat_nonnegative(x)
}

fn update_cell_widgets(backend: &mut AndroidBackend, id: EltId, _full_layout: bool) {
    if backend.tables.get(&id).map_or(true, |state| state.cell_widgets.is_empty())
    {
        return;
    }
    guard_some!(host = backend.host.clone());
    let density = backend.density;
    struct Update {
        host: GlobalRef, set_geometry: bool, left: i32, top: i32, width: i32, height: i32, set_translation: bool,
        tx: i32, ty: i32, set_visibility: bool, visible: bool,
    }
    let mut updates = Vec::new();
    let mut layer_update = None;
    let mut logical_updates = Vec::new();
    let focus_inside;
    let table_handle = backend.tables.get(&id).map(|state| state.core.base.handle).unwrap_or(0);
    let focused_child_id = bridge::focused_owner_within(&host, table_handle)
        .and_then(|handle| backend.handle_to_id.get(&handle).copied());
    {
        guard_some!(state = backend.tables.get_mut(&id));
        let header_height = if state.core.header_visible { grid::dp(density, grid::HEADER_HEIGHT_DP).max(1) } else {
            0
        };
        let sb_thickness = 2.max(grid::dp(density, 3.0));
        let sb_inset = grid::dp(density, 2.0);
        let sb_v = if state.core.base.show_scroll_bars && state.core.base.enabled && state.core.base.max_scroll_y > 0 {
            sb_thickness + sb_inset
        } else {
            0
        };
        let sb_h = if state.core.base.show_scroll_bars && state.core.base.enabled && state.core.base.max_scroll_x > 0 {
            sb_thickness + sb_inset
        } else {
            0
        };
        let layer_w = grid_core::sat_nonnegative((state.core.base.width as i64 - sb_v as i64).max(0));
        let layer_h = grid_core::sat_nonnegative((state.core.base.height as i64 - header_height as i64 - sb_h as i64).max(0));
        let geom = (0, header_height, layer_w, layer_h);
        if geom != state.cell_layer_geom {
            state.cell_layer_geom = geom;
            layer_update = Some((state.cell_layer.clone(), geom.0, geom.1, geom.2, geom.3));
        }
        focus_inside = bridge::focus_within(&host, state.core.base.handle)
            || bridge::pending_focus_within(&host, state.core.base.handle);
        let scroll_x = state.core.base.scroll_x;
        let scroll_y = state.core.base.scroll_y;
        for cell in state.cell_widgets.values_mut() {
            let mut valid = cell.row >= 0 && (cell.row as usize) < state.row_bounds.len() && cell.column >= 0
                && (cell.column as usize) < state.core.widths.len() && state.core.widths[cell.column as usize] > 0;
            let mut desired_geom = None;
            if valid {
                let bounds = state.row_bounds[cell.row as usize];
                valid = bounds.height > 0;
                if valid {
                    let column_width = state.core.widths[cell.column as usize];
                    let pad_x = grid::dp(density, 4.0).min(column_width / 4);
                    let pad_y = grid::dp(density, 4.0).min(bounds.height / 4);
                    let inner_width = (column_width - pad_x * 2).max(1);
                    let inner_height = (bounds.height - pad_y * 2).max(1);
                    let left = grid_core::sat_add(column_left(&state.core.widths, cell.column), pad_x);
                    let top = grid_core::sat_add(grid_core::sat_add(bounds.top, pad_y), -header_height);
                    desired_geom = Some((left, top, inner_width, inner_height));
                    if matches!(backend.kinds.get(&cell.child_id), Some(WidgetKind::ScrollBar | WidgetKind::GroupBox)) {
                        logical_updates.push((cell.child_id, inner_width, inner_height));
                    }
                }
            }
            let intersects = desired_geom.is_some_and(|(left, top, width, height)| {
                let screen_left = left as i64 - scroll_x as i64;
                let screen_top = top as i64 - scroll_y as i64;
                let screen_right = screen_left + width as i64;
                let screen_bottom = screen_top + height as i64;
                screen_right > 0 && screen_bottom > 0 && screen_left < layer_w as i64 && screen_top < layer_h as i64
            });
            let keep_focused = Some(cell.child_id) == focused_child_id;
            let visible = intersects || (keep_focused && desired_geom.is_some());
            let tx = -scroll_x;
            let ty = -scroll_y;
            let mut set_geometry = false;
            let mut set_translation = false;
            if let Some(geom) = desired_geom {
                if visible && cell.last_geom != geom {
                    cell.last_geom = geom;
                    set_geometry = true;
                }
                if visible && (cell.last_tx != tx || cell.last_ty != ty) {
                    cell.last_tx = tx;
                    cell.last_ty = ty;
                    set_translation = true;
                }
            }
            let set_visibility = cell.last_visible != visible;
            when!(set_visibility, cell.last_visible = visible;);
            if set_geometry || set_translation || set_visibility {
                let (left, top, width, height) = desired_geom.unwrap_or((0, 0, 0, 0));
                updates.push(Update {
                    host: cell.host.clone(), set_geometry, left, top, width, height, set_translation, tx, ty,
                    set_visibility, visible,
                });
            }
        }
    }
    for (child_id, pixel_w, pixel_h) in logical_updates {
        super::update_child_logical_size(backend, child_id, pixel_w, pixel_h, density);
    }
    guard_if!(updates.is_empty() && layer_update.is_none());
    let _ = host.post_ui(move |env, host| {
        if_some!((layer, x, y, w, h) = &layer_update, api::set_geometry_in_parent(env, layer, *x, *y, *w, *h)?;);
        for update in &updates {
            when!(update.set_geometry,
                api::set_geometry_in_parent(env, &update.host, update.left, update.top, update.width, update.height)?;);
            if update.set_translation {
                api::j_void!(env, &update.host, "android/view/View", "setTranslationX", "(F)V",
                    &[JValue::Float(update.tx as f32)])?;
                api::j_void!(env, &update.host, "android/view/View", "setTranslationY", "(F)V",
                    &[JValue::Float(update.ty as f32)])?;
            }
            if update.set_visibility {
                api::set_visibility(env, &update.host, if update.visible { api::VIEW_VISIBLE } else {
                    api::VIEW_INVISIBLE
                })?;
            }
        }
        when!(focus_inside, host.request_focus_check(env););
        Ok(())
    });
}

fn describe_cell_widget(widget_states: &HashMap<EltId, super::state::State>, kinds: &HashMap<EltId, WidgetKind>,
    child_id: EltId) -> String {
    guard_some!(kind = kinds.get(&child_id).copied());
    guard_some!(state = widget_states.get(&child_id));
    match kind {
        WidgetKind::ProgressBar => {
            let span = state.progress_max as f64 - state.progress_min as f64;
            let fraction = if span > 0.0 {
                ((state.progress_value - state.progress_min as f64) / span).clamp(0.0, 1.0)
            } else if state.progress_value >= state.progress_max as f64 {
                1.0
            } else {
                0.0
            };
            format!("{}%", (fraction * 100.0).round() as i32)
        }
        WidgetKind::Slider => {
            let span = state.slider_max - state.slider_min;
            let fraction = if span > 0 {
                ((state.slider_value - state.slider_min) as f64 / span as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            format!("{}%", (fraction * 100.0).round() as i32)
        }
        WidgetKind::DatePicker => "Date".to_string(), WidgetKind::TimePicker => "Time".to_string(),
        WidgetKind::SpinBox => format!("{}, -, +", state.spin_value),
        WidgetKind::DoubleSpinBox => format!("{}, -, +", state.dspin_value), WidgetKind::ComboBox => {
            if !state.last_text.is_empty() { state.last_text.clone() } else { state.combo_desired_text.clone() }
        }
        WidgetKind::Button| WidgetKind::Text| WidgetKind::TextField| WidgetKind::TextArea| WidgetKind::RichTextArea
        | WidgetKind::CheckBox| WidgetKind::RadioButton| WidgetKind::Hyperlink => state.last_text.clone(),
        WidgetKind::SelfDrawn => "Self-drawn canvas".to_string(), WidgetKind::ScrollBar => "Scroll bar".to_string(),
        _ => String::new(),
    }
}

fn table_accessibility_nodes(widget_states: &HashMap<EltId, super::state::State>, kinds: &HashMap<EltId, WidgetKind>,
    state: &State, density: f32) -> Vec<(i32, String, i32, i32, i32, i32, i32)> {
    let base = &state.core.base;
    let view_w = base.width.max(0);
    let view_h = base.height.max(0);
    guard_if!(view_w <= 0 || view_h <= 0, Vec::new());
    let header_height = if state.core.header_visible { grid::dp(density, grid::HEADER_HEIGHT_DP).max(1) } else { 0 };
    let enabled = base.enabled;
    let base_flags = if enabled { grid::A11Y_FLAG_ENABLED } else { 0 };
    let cell_lookup: HashMap<(i32, i32), EltId> = if state.cell_widgets.is_empty() { HashMap::new() } else {
        state.cell_widgets.values().filter(|cell| cell.row >= 0 && cell.column >= 0)
            .map(|cell| ((cell.row, cell.column), cell.child_id)).collect()
    };
    let mut nodes = grid_core::header_accessibility(&state.core, density, state.display_columns.len(),
        |column| &state.display_columns[column].title);
    for (row, bounds) in state.row_bounds.iter().enumerate() {
        guard_if!(bounds.height <= 0, continue);
        let top = bounds.top.saturating_sub(base.scroll_y);
        let bottom = top.saturating_add(bounds.height);
        let clip_top = header_height;
        guard_if!(bottom <= clip_top || top >= view_h, continue);
        let vis_top = top.max(clip_top).max(0);
        let vis_bottom = bottom.min(view_h);
        guard_if!(vis_bottom <= vis_top, continue);
        let width = state.core.doc_width.min(view_w).max(1);
        let mut description = format!("Row {}", row + 1);
        let parsed_row = state.parsed_rows.get(row);
        let mut content = String::new();
        for column in 0..state.display_columns.len() {
            let widget_text = cell_lookup.get(&(row as i32, column as i32))
                .map(|child_id| describe_cell_widget(widget_states, kinds, *child_id)).unwrap_or_default();
            let text = if !widget_text.trim().is_empty() {
                widget_text.trim().to_string()
            } else if let Some(markup) = parsed_row.and_then(|cells| cells.get(column)) {
                if let Some(progress) = markup.progress {
                    format!("{}%", (progress as f32 / 10.0).round() as i32)
                } else {
                    markup.text.trim().to_string()
                }
            } else {
                String::new()
            };
            if !text.is_empty() {
                when!(!content.is_empty(), content.push_str(", "););
                content.push_str(&text);
            }
        }
        if !content.is_empty() {
            description.push_str(": ");
            description.push_str(&content);
        }
        let mut flags = base_flags | grid::A11Y_FLAG_CLICKABLE;
        when!(!state.core.no_selection && state.selection.contains(&row), flags |= grid::A11Y_FLAG_SELECTED;);
        nodes.push((row as i32, description, 0, vis_top, width, vis_bottom, flags));
    }
    nodes
}

fn redraw(backend: &mut AndroidBackend, id: EltId) {
    let should_draw = backend.tables.get_mut(&id).is_some_and(|state| state.core.begin_draw());
    guard_if!(!should_draw);
    guard_some!(host = backend.host.clone());
    let density = backend.density;
    let theme = host.android_theme.clone();
    let (width, height, encoded) = {
        guard_some!(state = backend.tables.get(&id));
        let base = &state.core.base;
        let width = base.width.max(1);
        let height = base.height.max(1);
        let mut canvas = GridCanvas::new(width, height);
        canvas.fill_rect(0, 0, width, height, base.grid_background(&theme));
        canvas.push_clip(0, 0, width, height);

        let view_top = base.scroll_y;
        let view_bottom = grid_core::sat_add(base.scroll_y, base.height);
        let grid_line = (density * 0.5).round().max(1.0) as i32;
        let line_color = base.grid_line_color(&theme);
        let default_fg = base.grid_text_color(&theme);
        let cell_lookup: HashMap<(i32, i32), EltId> = if state.cell_widgets.is_empty() { HashMap::new() } else {
            state.cell_widgets.values().filter(|cell| cell.row >= 0 && cell.column >= 0)
                .map(|cell| ((cell.row, cell.column), cell.child_id)).collect()
        };
        let empty_markup = CellMarkup::default();
        for (row, bounds) in state.row_bounds.iter().enumerate() {
            let row_bottom = grid_core::sat_add(bounds.top, bounds.height);
            guard_if!(bounds.height <= 0 || row_bottom < view_top || bounds.top > view_bottom, continue);
            let selected = !state.core.no_selection && state.selection.contains(&row);
            if selected {
                canvas.fill_rect(-base.scroll_x, bounds.top - base.scroll_y, state.core.doc_width,
                    row_bottom - bounds.top, base.selection_color(&theme));
            }
            let parsed_cells = state.parsed_rows.get(row);
            let mut x = 0i32;
            for column in 0..state.display_columns.len() {
                let column_width = state.core.widths.get(column).copied().unwrap_or(0).max(0);
                guard_if!(column_width <= 0, continue);
                let markup = parsed_cells.and_then(|cells| cells.get(column)).unwrap_or(&empty_markup);
                let has_widget = cell_lookup.contains_key(&(row as i32, column as i32));
                let spec = &state.display_columns[column];
                base.draw_cell_markup(&mut canvas, &theme, density, (x - base.scroll_x) as f32,
                    (bounds.top - base.scroll_y) as f32, column_width as f32, bounds.height as f32, markup, spec.align,
                    state.word_wrap, 0.0, default_fg, has_widget);
                let column_right = grid_core::sat_add(x, column_width);
                if state.core.show_grid && column + 1 < state.display_columns.len() && column_width > 1
                {
                    canvas.fill_rect(column_right - grid_line - base.scroll_x, bounds.top - base.scroll_y, grid_line,
                        bounds.height, line_color);
                }
                x = column_right;
            }
            if state.core.show_grid && bounds.height > 1 {
                canvas.fill_rect(-base.scroll_x, row_bottom - grid_line - base.scroll_y, state.core.doc_width,
                    grid_line, line_color);
            }
        }
        canvas.pop_clip();
        grid_core::draw_header(&mut canvas, &state.core, &theme, density, state.display_columns.len(), |column| {
                let spec = &state.display_columns[column];
                (&spec.title, spec.align)
            });
        base.draw_scrollbars(&mut canvas, &theme, density);
        if host.accessibility_active.load(Ordering::Relaxed) {
            let nodes = table_accessibility_nodes(&backend.widget_states, &backend.kinds, state, density);
            grid::update_accessibility(&host, base.handle, base, &nodes);
        }
        (width, height, canvas.encode(&base.sent_images))
    };
    if_some!(state = backend.tables.get_mut(&id),
        grid_core::deliver_frame(&host, &mut state.core, width, height, encoded, "table"););
}







pub(in crate::ports::android) fn refresh_accessibility(backend: &mut AndroidBackend, id: EltId) {
    guard_some!(host = backend.host.clone());
    let density = backend.density;
    guard_some!(state = backend.tables.get(&id));
    let nodes = table_accessibility_nodes(&backend.widget_states, &backend.kinds, state, density);
    grid::update_accessibility(&host, state.core.base.handle, &state.core.base, &nodes);
}





fn hit_row_at(state: &State, density: f32, _doc_x: i32, doc_y: i32) -> i32 {
    let header = if state.core.header_visible { grid::dp(density, grid::HEADER_HEIGHT_DP).max(1) } else { 0 };
    guard_if!(doc_y < header, -1);
    for (row, bounds) in state.row_bounds.iter().enumerate() {
        if bounds.height > 0 && doc_y >= bounds.top && doc_y < grid_core::sat_add(bounds.top, bounds.height)
        {
            return row as i32;
        }
    }
    -1
}

fn apply_selection_for_tap(backend: &mut AndroidBackend, id: EltId, row: usize) {
    guard_some!(state = backend.tables.get_mut(&id));
    guard_if!(row >= state.parsed_rows.len() || state.core.no_selection);
    guard_if!(state.selection.len() == 1 && state.selection[0] == row);
    state.selection.clear();
    state.selection.push(row);
    redraw(backend, id);
    let selection = backend.tables.get(&id).map(|state| state.selection.clone()).unwrap_or_default();
    backend.fire_event(id, Event::SelectionChanged(selection));
}

fn emit_table_single_tap(backend: &mut AndroidBackend, id: EltId, row: i32) {
    let valid = backend.tables.get(&id).is_some_and(|state| row >= 0 && (row as usize) < state.parsed_rows.len());
    guard_if!(!valid);
    let row_usize = row as usize;
    backend.fire_event(id, Event::RowClicked(row_usize));
    apply_selection_for_tap(backend, id, row_usize);
}
fn handle_table_row_tap(backend: &mut AndroidBackend, id: EltId, row: i32, down_x: f32, down_y: f32) {
    if row < 0 {
        flush_pending_single_tap(backend, id);
        return;
    }
    guard_some!(host = backend.host.clone());
    let valid = backend.tables.get(&id).is_some_and(|state| (row as usize) < state.parsed_rows.len());
    if !valid {
        flush_pending_single_tap(backend, id);
        return;
    }
    let decision = {
        guard_some!(state = backend.tables.get_mut(&id));
        grid_core::classify_tap(&mut state.core, &host, row, down_x, down_y)
    };
    if_some!(previous_row = decision.previous, emit_table_single_tap(backend, id, previous_row););
    if decision.double {
        let row_usize = row as usize;
        backend.fire_event(id, Event::RowClicked(row_usize));
        backend.fire_event(id, Event::RowDoubleClicked(row_usize));
        apply_selection_for_tap(backend, id, row_usize);
        return;
    }
    guard_some!(state = backend.tables.get_mut(&id));
    grid_core::schedule_single_tap(&mut state.core, &host, row, down_x, down_y);
}
pub(in crate::ports::android) fn flush_repaint(backend: &mut AndroidBackend, id: EltId) {
    guard_if!(!backend.tables.contains_key(&id));
    update_cell_widgets(backend, id, false);
    redraw(backend, id);
}
fn repaint_after_scroll(backend: &mut AndroidBackend, id: EltId) {
    update_cell_widgets(backend, id, false);
    redraw(backend, id);
}
grid_core::grid_scroll_handlers!(tables, repaint_after_scroll);
grid_core::grid_flush_pending_tap!(tables, emit_table_single_tap);
fn click_accessibility_row(backend: &mut AndroidBackend, id: EltId, virtual_id: i32, action: i32) {
    if virtual_id >= 0 && action == grid::A11Y_ACTION_CLICK {
        let valid = backend.tables.get(&id).is_some_and(|state| (virtual_id as usize) < state.parsed_rows.len());
        if valid {
            let row = virtual_id as usize;
            backend.fire_event(id, Event::RowClicked(row));
            apply_selection_for_tap(backend, id, row);
        }
    }
}
grid_core::grid_a11y_action!(tables, click_accessibility_row);
grid_core::grid_touch_handler!(tables, emit_table_single_tap, touch_row_tap, touch_context_row);

fn touch_row_tap(backend: &mut AndroidBackend, id: EltId, row: i32, _doc_x: i32, down_x: f32, down_y: f32) {
    handle_table_row_tap(backend, id, row, down_x, down_y);
}

fn touch_context_row(backend: &AndroidBackend, id: EltId, density: f32, doc_x: i32, doc_y: i32, header_touch: bool,
) -> Option<usize> {
    let state = backend.tables.get(&id)?;
    guard_if!(header_touch, None);
    let row = hit_row_at(state, density, doc_x, doc_y);
    (row >= 0 && (row as usize) < state.parsed_rows.len()).then_some(row as usize)
}
