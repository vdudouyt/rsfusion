//! Native `<Table>` port: rendering is a single pixel-coordinate display list
//! per repaint (`GridCanvas`), while native cell widgets live in clipping
//! `FrameLayout` hosts translated with the scroll offsets.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime};
use super::super::jni_support::{global_ref, new_object};
use super::super::support;
use super::super::AndroidBackend;
use super::grid::{self, CellMarkup, GridBase, ALIGN_LEFT, CELL_FONT_SP, MAX_GRID_COLUMNS};
use super::grid_canvas::GridCanvas;
use crate::tree::{EltId, Event, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind};
use jni::objects::{GlobalRef, JValue};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub(in crate::ports::android) struct ColumnSpec {
    pub title: String,
    pub weight: i32,
    pub width: i32,
    pub align: i32,
}

impl Default for ColumnSpec {
    fn default() -> Self {
        Self {
            title: String::new(),
            weight: 1,
            width: 0,
            align: ALIGN_LEFT,
        }
    }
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

#[derive(Clone, Copy)]
pub(in crate::ports::android) struct PendingTap {
    pub generation: u64,
    pub row: i32,
    pub down_x: f32,
    pub down_y: f32,
    pub when: Instant,
}

#[derive(Default)]
pub(in crate::ports::android) struct TouchState {
    pub active: bool,
    pub down_x: f32,
    pub down_y: f32,
    pub last_x: f32,
    pub last_y: f32,
    pub dragging: bool,
    pub moved: bool,
    pub header_touch: bool,
    pub long_press_fired: bool,
    pub gesture_generation: u64,
    pub single_generation: u64,
    pub pending_single: Option<PendingTap>,
    pub fling_generation: u64,
    pub fling_active: bool,
    pub fling_vx: f32,
    pub fling_vy: f32,
    pub fling_last: Option<Instant>,
    pub samples: VecDeque<(i64, f32, f32)>,
}

pub(in crate::ports::android) struct State {
    pub base: GridBase,
    pub columns: Vec<ColumnSpec>,
    pub display_columns: Vec<ColumnSpec>,
    pub parsed_rows: Vec<Vec<CellMarkup>>,
    pub selection: Vec<usize>,
    pub row_bounds: Vec<RowBounds>,
    pub row_height_overrides: HashMap<usize, i32>,
    pub cell_widgets: HashMap<EltId, CellWidget>,
    pub pending_cells: HashMap<EltId, (i32, i32)>,
    pub widths: Vec<i32>,
    pub doc_width: i32,
    pub row_height_dp: f32,
    pub word_wrap: bool,
    pub show_grid: bool,
    pub header_visible: bool,
    pub no_selection: bool,
    pub cell_layer: GlobalRef,
    pub cell_layer_geom: (i32, i32, i32, i32),
    pub frame_in_flight: bool,
    pub frame_dirty: bool,
    pub frame_reject_streak: u32,
    pub frame_retry_scheduled: bool,
    pub touch: TouchState,
}

impl State {
    fn new(base: GridBase, cell_layer: GlobalRef) -> Self {
        Self {
            base,
            columns: Vec::new(),
            display_columns: Vec::new(),
            parsed_rows: Vec::new(),
            selection: Vec::new(),
            row_bounds: Vec::new(),
            row_height_overrides: HashMap::new(),
            cell_widgets: HashMap::new(),
            pending_cells: HashMap::new(),
            widths: Vec::new(),
            doc_width: 0,
            row_height_dp: 44.0,
            word_wrap: true,
            show_grid: true,
            header_visible: true,
            no_selection: false,
            cell_layer,
            cell_layer_geom: (i32::MIN, i32::MIN, 0, 0),
            frame_in_flight: false,
            frame_dirty: false,
            frame_reject_streak: 0,
            frame_retry_scheduled: false,
            touch: TouchState::default(),
        }
    }
}

fn sat_add(a: i32, b: i32) -> i32 {
    (a as i64).saturating_add(b as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn sat_nonnegative(value: i64) -> i32 {
    if value <= 0 {
        0
    } else if value >= i32::MAX as i64 {
        i32::MAX
    } else {
        value as i32
    }
}

fn sat_round_nonnegative(value: f64) -> i32 {
    if !(value > 0.0) || value.is_nan() {
        0
    } else if value >= i32::MAX as f64 {
        i32::MAX
    } else {
        value.round() as i32
    }
}

pub(super) fn create(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    parent_handle: Option<u64>,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let window_handle = backend
        .window_of
        .get(&id)
        .and_then(|w| backend.id_to_handle.get(w).copied())
        .unwrap_or(0);
    let Some(base) =
        grid::create_grid_base(backend, handle, parent_handle, window_handle, "Table")
    else {
        return false;
    };
    let Some(root) = host.view_ref(handle) else {
        return false;
    };
    let layer_result = host.call_ui(move |env, host| {
        let layer = api::new_view(env, "android/widget/FrameLayout", host)?;
        api::call_void(env, &layer, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &layer, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(1)])?;
        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(III)V",
            &[JValue::Int(0), JValue::Int(0), JValue::Int(top_left)],
        )?;
        api::add_view(env, &root, &layer, Some(&params))?;
        global_ref(env, &layer)
    });
    let Ok(cell_layer) = layer_result else {
        support::log_error(&format!("table cell layer creation failed for handle {handle}"));
        return false;
    };
    backend.tables.insert(id, State::new(base, cell_layer));
    true
}

pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId) {
    if let Some(state) = backend.tables.remove(&id) {
        if let Some(host) = backend.host.as_ref() {
            grid::destroy_grid_base(host, &state.base);
        }
    }
}

pub(super) fn apply_geometry(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    rect: crate::types::Rect,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let density = backend.density;
    if super::splitter::is_pane_descendant(backend, id) {
        return super::splitter::apply_child_geometry(backend, id, handle, rect);
    }
    let Some(state) = backend.tables.get_mut(&id) else {
        return false;
    };
    grid::apply_grid_geometry(&host, &mut state.base, handle, rect, density);
    relayout(backend, id);
    true
}

pub(super) fn is_cell_descendant(backend: &AndroidBackend, id: EltId) -> bool {
    let mut current = backend.widget_parents.get(&id).copied().flatten();
    while let Some(parent) = current {
        if backend.kinds.get(&parent) == Some(&WidgetKind::Table) {
            return true;
        }
        current = backend.widget_parents.get(&parent).copied().flatten();
    }
    false
}

pub(super) fn query(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (200, 150),
        QueryKind::MinSizeHint => (80, 60),
    })
}

pub(in crate::ports::android) fn adopt_cell_child(
    backend: &mut AndroidBackend,
    table_id: EltId,
    child_id: EltId,
    child_handle: u64,
) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(child_view) = host.view_ref(child_handle) else {
        return;
    };
    let Some(cell_layer) = backend.tables.get(&table_id).map(|s| s.cell_layer.clone()) else {
        return;
    };
    let child_view_for_ui = child_view.clone();
    let result = host.call_ui(move |env, host| {
        let cell_host = api::new_view(env, "android/widget/FrameLayout", host)?;
        api::call_void(env, &cell_host, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &cell_host, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(1)])?;
        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let outer = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(III)V",
            &[JValue::Int(0), JValue::Int(0), JValue::Int(top_left)],
        )?;
        api::add_view(env, &cell_layer, &cell_host, Some(&outer))?;
        api::remove_from_parent(env, &child_view_for_ui)?;
        let inner = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(-1)],
        )?;
        api::add_view(env, &cell_host, &child_view_for_ui, Some(&inner))?;
        api::set_visibility(env, &cell_host, api::VIEW_INVISIBLE)?;
        global_ref(env, &cell_host)
    });
    let Ok(cell_host) = result else {
        support::log_error(&format!("table cell host creation failed for child {child_handle}"));
        return;
    };
    let Some(state) = backend.tables.get_mut(&table_id) else {
        return;
    };
    let mut row = -1;
    let mut column = -1;
    if let Some((r, c)) = state.pending_cells.remove(&child_id) {
        row = r;
        column = c;
    }
    clear_occupant(state, child_id, row, column);
    state.cell_widgets.insert(
        child_id,
        CellWidget {
            child_id,
            host: cell_host,
            row,
            column,
            last_visible: false,
            last_geom: (i32::MIN, i32::MIN, 0, 0),
            last_tx: 0,
            last_ty: 0,
        },
    );
    if row >= 0 && column >= 0 {
        relayout(backend, table_id);
    }
}

pub(super) fn remove_cell_child(backend: &mut AndroidBackend, child_id: EltId) -> bool {
    let Some(table_id) = backend
        .tables
        .iter()
        .find_map(|(id, s)| s.cell_widgets.contains_key(&child_id).then_some(*id))
    else {
        let mut removed_pending = false;
        for state in backend.tables.values_mut() {
            if state.pending_cells.remove(&child_id).is_some() {
                removed_pending = true;
            }
        }
        return removed_pending;
    };
    let Some(host_ref) = backend
        .tables
        .get_mut(&table_id)
        .and_then(|s| s.cell_widgets.remove(&child_id))
    else {
        return false;
    };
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
    if row < 0 || column < 0 {
        return;
    }
    for cell in state.cell_widgets.values_mut() {
        if cell.child_id != child_id && cell.row == row && cell.column == column {
            cell.row = -1;
            cell.column = -1;
        }
    }
}

pub(in crate::ports::android) fn set_cell(
    backend: &mut AndroidBackend,
    table: EltId,
    child: EltId,
    _table_handle: u64,
    _child_handle: u64,
    row: i32,
    column: i32,
) {
    if row < 0 || column < 0 {
        return;
    }
    if column as usize >= MAX_GRID_COLUMNS {
        support::log_warn(&format!("ignoring unreasonable table SetCell column {column}"));
        return;
    }
    let Some(state) = backend.tables.get_mut(&table) else {
        return;
    };
    if !state.cell_widgets.contains_key(&child) {
        state.pending_cells.insert(child, (row, column));
        return;
    }
    clear_occupant(state, child, row, column);
    let hidden_hosts: Vec<GlobalRef> = state
        .cell_widgets
        .values()
        .filter(|cell| cell.child_id != child && cell.row == -1 && cell.column == -1)
        .map(|cell| cell.host.clone())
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

pub(in crate::ports::android) fn resize(backend: &mut AndroidBackend, id: EltId) {
    relayout(backend, id);
}

pub(in crate::ports::android) fn set_enabled(backend: &mut AndroidBackend, id: EltId, enabled: bool) {
    if let Some(state) = backend.tables.get_mut(&id) {
        state.base.enabled = enabled;
    }
    update_cell_widgets(backend, id, true);
    redraw(backend, id);
}

pub(in crate::ports::android) fn apply(
    backend: &mut AndroidBackend,
    id: EltId,
    _handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.columns.clear();
            for raw in columns {
                if state.columns.len() >= MAX_GRID_COLUMNS {
                    support::log_warn(&format!(
                        "table column metadata truncated at {MAX_GRID_COLUMNS} columns"
                    ));
                    break;
                }
                let mut spec = ColumnSpec::default();
                if let Some(title) = raw.first() {
                    spec.title = title.clone();
                }
                if let Some(weight) = raw.get(1) {
                    if !weight.trim().is_empty() {
                        spec.weight = weight.trim().parse::<i32>().unwrap_or(1);
                    }
                }
                if let Some(width) = raw.get(2) {
                    if !width.trim().is_empty() {
                        let w = width.trim().parse::<i32>().unwrap_or(0);
                        spec.width = if w > 0 { w } else { 0 };
                    }
                }
                if let Some(align) = raw.get(3) {
                    spec.align = grid::parse_align(Some(align));
                }
                state.columns.push(spec);
            }
            relayout(backend, id);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            // Cell markup icons are rare; decode PNG bytes when present and
            // prune icons no longer referenced by the current rows.
            let icons = support::collect_markup_icons(rows);
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            let mut decoded_icons = HashMap::new();
            for (name, bytes) in icons {
                if let Some(image) = decode_icon(bytes) {
                    decoded_icons.insert(name, image);
                }
            }
            state.base.icons = decoded_icons;
            grid::sync_sent_images_with_icons(&mut state.base);
            state.parsed_rows.clear();
            state.row_height_overrides.clear();
            for (row_index, row) in rows.iter().enumerate() {
                let mut parsed_row = Vec::with_capacity(row.len());
                let mut height = None;
                for raw in row {
                    let markup = CellMarkup::parse(raw);
                    if markup.rowheight.is_some() {
                        height = markup.rowheight;
                    }
                    parsed_row.push(markup);
                }
                if let Some(height) = height {
                    state.row_height_overrides.insert(row_index, height);
                }
                state.parsed_rows.push(parsed_row);
            }
            state
                .selection
                .retain(|row| *row < state.parsed_rows.len());
            relayout(backend, id);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.selection.clear();
            for &row in rows {
                state.selection.push(row);
            }
            redraw(backend, id);
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.header_visible = *show;
            relayout(backend, id);
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.show_grid = *show;
            redraw(backend, id);
            true
        }
        (PropKind::WordWrap, PropValue::Bool(wrap)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.word_wrap = *wrap;
            redraw(backend, id);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.row_height_dp = (*height).clamp(0, i32::MAX as i64) as f32;
            relayout(backend, id);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.no_selection = *no_selection;
            redraw(backend, id);
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.base.show_scroll_bars = *show;
            update_cell_widgets(backend, id, true);
            redraw(backend, id);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            let argb = api::argb_rgb(r, g, b);
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.base.set_grid_text_color(argb, inherit);
            redraw(backend, id);
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            let argb = api::argb_rgb(r, g, b);
            let Some(state) = backend.tables.get_mut(&id) else {
                return false;
            };
            state.base.set_grid_background_color(argb, inherit);
            redraw(backend, id);
            true
        }
        _ => false,
    }
}

fn decode_icon(bytes: &'static [u8]) -> Option<crate::canvas::RgbaImage> {
    grid::decode_icon_png(bytes)
}

fn effective_columns(state: &State) -> Vec<ColumnSpec> {
    if !state.columns.is_empty() {
        return state.columns.clone();
    }
    let mut count = 0usize;
    for row in &state.parsed_rows {
        count = count.max(row.len());
    }
    for cell in state.cell_widgets.values() {
        if cell.row >= 0 && cell.column >= 0 {
            count = count.max(cell.column as usize + 1);
        }
    }
    if count == 0 {
        return Vec::new();
    }
    if count > MAX_GRID_COLUMNS {
        support::log_warn(&format!(
            "table synthetic columns capped at {MAX_GRID_COLUMNS} (requested {count})"
        ));
        count = MAX_GRID_COLUMNS;
    }
    vec![ColumnSpec::default(); count]
}

fn weighted_widths(weights: &[i32], usable: i32) -> Vec<i32> {
    let count = weights.len();
    let mut result = vec![0i32; count];
    if count == 0 || usable <= 0 {
        return result;
    }
    let mut shares: Vec<i64> = weights.iter().map(|w| (*w).max(0) as i64).collect();
    let mut total: i64 = shares
        .iter()
        .copied()
        .fold(0i64, |a, b| a.saturating_add(b));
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
        result[i] = sat_nonnegative(product / total);
        assigned = assigned.saturating_add(result[i] as i64);
        if shares[i] > 0 {
            last = i as i32;
        }
    }
    if last >= 0 {
        let extra = sat_nonnegative((usable as i64 - assigned).max(0));
        result[last as usize] = sat_add(result[last as usize], extra);
    }
    result
}

fn compute_column_widths(specs: &[ColumnSpec], usable: i32, density: f32) -> Vec<i32> {
    let count = specs.len();
    let mut result = vec![0i32; count];
    if count == 0 || usable <= 0 {
        return result;
    }
    let has_fixed = specs.iter().any(|spec| spec.width > 0);
    if !has_fixed {
        let weights: Vec<i32> = specs.iter().map(|spec| spec.weight).collect();
        return weighted_widths(&weights, usable);
    }
    let mut fixed_total = 0i64;
    let mut flexible = Vec::new();
    for (i, spec) in specs.iter().enumerate() {
        if spec.width > 0 {
            result[i] = sat_nonnegative(grid::dp(density, spec.width as f32) as i64);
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
            for (idx, &col) in flexible.iter().enumerate() {
                result[col] = shares[idx];
            }
        } else {
            for &col in &flexible {
                result[col] = sat_nonnegative(grid::dp(density, 100.0) as i64);
            }
        }
    }
    let total: i64 = result
        .iter()
        .map(|w| (*w).max(0) as i64)
        .fold(0i64, |a, b| a.saturating_add(b));
    if total <= usable as i64 {
        let extra = sat_nonnegative((usable as i64 - total).max(0));
        result[count - 1] = sat_add(result[count - 1], extra);
    }
    result
}

fn row_height_px(state: &State, row_index: usize, density: f32) -> i32 {
    if let Some(&override_dp) = state.row_height_overrides.get(&row_index) {
        return sat_nonnegative(grid::dp(density, override_dp as f32) as i64);
    }
    sat_round_nonnegative(state.row_height_dp as f64 * density as f64)
}

fn relayout(backend: &mut AndroidBackend, id: EltId) {
    let density = backend.density;
    let Some(state) = backend.tables.get_mut(&id) else {
        return;
    };
    let view_width = state.base.width.max(0);
    let view_height = state.base.height.max(0);
    let display_columns = effective_columns(state);
    let widths = compute_column_widths(&display_columns, view_width, density);
    let total: i64 = widths
        .iter()
        .map(|w| (*w).max(0) as i64)
        .fold(0i64, |a, b| a.saturating_add(b));
    let doc_width = sat_nonnegative(total.max(view_width as i64));
    let header_height = if state.header_visible {
        grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
    } else {
        0
    };
    let mut row_bounds = Vec::with_capacity(state.parsed_rows.len());
    let mut y = header_height as i64;
    for row in 0..state.parsed_rows.len() {
        let bounds = RowBounds {
            top: sat_nonnegative(y),
            height: row_height_px(state, row, density),
        };
        row_bounds.push(bounds);
        y = y.saturating_add(bounds.height as i64);
    }
    let doc_height = sat_nonnegative(y.max(view_height as i64));
    state.display_columns = display_columns;
    state.widths = widths;
    state.doc_width = doc_width;
    state.row_bounds = row_bounds;
    state.base.set_grid_content_size(doc_width, doc_height);
    if let Some(host) = backend.host.clone() {
        if let Some(state) = backend.tables.get_mut(&id) {
            grid::sync_intercept_scrollable(&host, &mut state.base);
        }
    }
    update_cell_widgets(backend, id, true);
    redraw(backend, id);
}

fn column_left(widths: &[i32], column: i32) -> i32 {
    let mut x = 0i64;
    for i in 0..column.max(0) as usize {
        if i >= widths.len() {
            break;
        }
        x = x.saturating_add(widths[i].max(0) as i64);
    }
    sat_nonnegative(x)
}

fn update_cell_widgets(backend: &mut AndroidBackend, id: EltId, _full_layout: bool) {
    if backend
        .tables
        .get(&id)
        .map_or(true, |state| state.cell_widgets.is_empty())
    {
        return;
    }
    let Some(host) = backend.host.clone() else {
        return;
    };
    let density = backend.density;
    struct Update {
        host: GlobalRef,
        set_geometry: bool,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        set_translation: bool,
        tx: i32,
        ty: i32,
        set_visibility: bool,
        visible: bool,
    }
    let mut updates = Vec::new();
    let mut layer_update = None;
    let mut logical_updates = Vec::new();
    let focus_inside;
    let table_handle = backend
        .tables
        .get(&id)
        .map(|state| state.base.handle)
        .unwrap_or(0);
    let focused_child_id = bridge::focused_owner_within(&host, table_handle)
        .and_then(|handle| backend.handle_to_id.get(&handle).copied());
    {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        let header_height = if state.header_visible {
            grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
        } else {
            0
        };
        let sb_thickness = 2.max(grid::dp(density, 3.0));
        let sb_inset = grid::dp(density, 2.0);
        let sb_v = if state.base.show_scroll_bars && state.base.enabled && state.base.max_scroll_y > 0 {
            sb_thickness + sb_inset
        } else {
            0
        };
        let sb_h = if state.base.show_scroll_bars && state.base.enabled && state.base.max_scroll_x > 0 {
            sb_thickness + sb_inset
        } else {
            0
        };
        let layer_w = sat_nonnegative((state.base.width as i64 - sb_v as i64).max(0));
        let layer_h = sat_nonnegative((state.base.height as i64 - header_height as i64 - sb_h as i64).max(0));
        let geom = (0, header_height, layer_w, layer_h);
        if geom != state.cell_layer_geom {
            state.cell_layer_geom = geom;
            layer_update = Some((state.cell_layer.clone(), geom.0, geom.1, geom.2, geom.3));
        }
        focus_inside = bridge::focus_within(&host, state.base.handle)
            || bridge::pending_focus_within(&host, state.base.handle);
        let scroll_x = state.base.scroll_x;
        let scroll_y = state.base.scroll_y;
        for cell in state.cell_widgets.values_mut() {
            let mut valid = cell.row >= 0
                && (cell.row as usize) < state.row_bounds.len()
                && cell.column >= 0
                && (cell.column as usize) < state.widths.len()
                && state.widths[cell.column as usize] > 0;
            let mut desired_geom = None;
            if valid {
                let bounds = state.row_bounds[cell.row as usize];
                valid = bounds.height > 0;
                if valid {
                    let column_width = state.widths[cell.column as usize];
                    let pad_x = grid::dp(density, 4.0).min(column_width / 4);
                    let pad_y = grid::dp(density, 4.0).min(bounds.height / 4);
                    let inner_width = (column_width - pad_x * 2).max(1);
                    let inner_height = (bounds.height - pad_y * 2).max(1);
                    let left = sat_add(column_left(&state.widths, cell.column), pad_x);
                    let top = sat_add(sat_add(bounds.top, pad_y), -header_height);
                    desired_geom = Some((left, top, inner_width, inner_height));
                    if matches!(
                        backend.kinds.get(&cell.child_id),
                        Some(WidgetKind::ScrollBar | WidgetKind::GroupBox)
                    ) {
                        logical_updates.push((cell.child_id, inner_width, inner_height));
                    }
                }
            }
            let intersects = desired_geom.is_some_and(|(left, top, width, height)| {
                let screen_left = left as i64 - scroll_x as i64;
                let screen_top = top as i64 - scroll_y as i64;
                let screen_right = screen_left + width as i64;
                let screen_bottom = screen_top + height as i64;
                screen_right > 0
                    && screen_bottom > 0
                    && screen_left < layer_w as i64
                    && screen_top < layer_h as i64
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
            if set_visibility {
                cell.last_visible = visible;
            }
            if set_geometry || set_translation || set_visibility {
                let (left, top, width, height) = desired_geom.unwrap_or((0, 0, 0, 0));
                updates.push(Update {
                    host: cell.host.clone(),
                    set_geometry,
                    left,
                    top,
                    width,
                    height,
                    set_translation,
                    tx,
                    ty,
                    set_visibility,
                    visible,
                });
            }
        }
    }
    for (child_id, pixel_w, pixel_h) in logical_updates {
        super::update_child_logical_size(backend, child_id, pixel_w, pixel_h, density);
    }
    if updates.is_empty() && layer_update.is_none() {
        return;
    }
    let _ = host.post_ui(move |env, host| {
        if let Some((layer, x, y, w, h)) = &layer_update {
            api::set_geometry_in_parent(env, layer, *x, *y, *w, *h)?;
        }
        for update in &updates {
            if update.set_geometry {
                api::set_geometry_in_parent(
                    env,
                    &update.host,
                    update.left,
                    update.top,
                    update.width,
                    update.height,
                )?;
            }
            if update.set_translation {
                api::call_void(
                    env,
                    &update.host,
                    "android/view/View",
                    "setTranslationX",
                    "(F)V",
                    &[JValue::Float(update.tx as f32)],
                )?;
                api::call_void(
                    env,
                    &update.host,
                    "android/view/View",
                    "setTranslationY",
                    "(F)V",
                    &[JValue::Float(update.ty as f32)],
                )?;
            }
            if update.set_visibility {
                api::set_visibility(
                    env,
                    &update.host,
                    if update.visible {
                        api::VIEW_VISIBLE
                    } else {
                        api::VIEW_INVISIBLE
                    },
                )?;
            }
        }
        if focus_inside {
            host.request_focus_check(env);
        }
        Ok(())
    });
}

fn describe_cell_widget(
    widget_states: &HashMap<EltId, super::state::State>,
    kinds: &HashMap<EltId, WidgetKind>,
    child_id: EltId,
) -> String {
    let Some(kind) = kinds.get(&child_id).copied() else {
        return String::new();
    };
    let Some(state) = widget_states.get(&child_id) else {
        return String::new();
    };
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
        WidgetKind::DatePicker => "Date".to_string(),
        WidgetKind::TimePicker => "Time".to_string(),
        WidgetKind::SpinBox => format!("{}, -, +", state.spin_value),
        WidgetKind::DoubleSpinBox => format!("{}, -, +", state.dspin_value),
        WidgetKind::ComboBox => {
            if !state.last_text.is_empty() {
                state.last_text.clone()
            } else {
                state.combo_desired_text.clone()
            }
        }
        WidgetKind::Button
        | WidgetKind::Text
        | WidgetKind::TextField
        | WidgetKind::TextArea
        | WidgetKind::RichTextArea
        | WidgetKind::CheckBox
        | WidgetKind::RadioButton
        | WidgetKind::Hyperlink => state.last_text.clone(),
        WidgetKind::SelfDrawn => "Self-drawn canvas".to_string(),
        WidgetKind::ScrollBar => "Scroll bar".to_string(),
        _ => String::new(),
    }
}

fn table_accessibility_nodes(
    widget_states: &HashMap<EltId, super::state::State>,
    kinds: &HashMap<EltId, WidgetKind>,
    state: &State,
    density: f32,
) -> Vec<(i32, String, i32, i32, i32, i32, i32)> {
    const HEADER_ID_BASE: i32 = 0x4000_0000;
    let base = &state.base;
    let view_w = base.width.max(0);
    let view_h = base.height.max(0);
    if view_w <= 0 || view_h <= 0 {
        return Vec::new();
    }
    let header_height = if state.header_visible {
        grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
    } else {
        0
    };
    let enabled = base.enabled;
    let base_flags = if enabled { grid::A11Y_FLAG_ENABLED } else { 0 };
    let cell_lookup: HashMap<(i32, i32), EltId> = if state.cell_widgets.is_empty() {
        HashMap::new()
    } else {
        state
            .cell_widgets
            .values()
            .filter(|cell| cell.row >= 0 && cell.column >= 0)
            .map(|cell| ((cell.row, cell.column), cell.child_id))
            .collect()
    };
    let mut nodes = Vec::new();
    if state.header_visible && header_height > 0 {
        let mut x = 0i32;
        for (column, spec) in state.display_columns.iter().enumerate() {
            let width = state.widths.get(column).copied().unwrap_or(0).max(0);
            if width > 0 {
                let doc_right = sat_add(x, width);
                let left = sat_add(x, -base.scroll_x);
                let right = sat_add(doc_right, -base.scroll_x);
                let vis_left = left.max(0);
                let vis_right = right.min(view_w);
                if vis_right > vis_left {
                    let title = spec.title.trim();
                    let description = if title.is_empty() {
                        format!("Column {}", column + 1)
                    } else {
                        format!("Column {}: {title}", column + 1)
                    };
                    nodes.push((
                        HEADER_ID_BASE + column as i32,
                        description,
                        vis_left,
                        0,
                        vis_right,
                        header_height,
                        base_flags | grid::A11Y_FLAG_CLICKABLE,
                    ));
                }
                x = doc_right;
            }
        }
    }
    for (row, bounds) in state.row_bounds.iter().enumerate() {
        if bounds.height <= 0 {
            continue;
        }
        let top = bounds.top.saturating_sub(base.scroll_y);
        let bottom = top.saturating_add(bounds.height);
        let clip_top = header_height;
        if bottom <= clip_top || top >= view_h {
            continue;
        }
        let vis_top = top.max(clip_top).max(0);
        let vis_bottom = bottom.min(view_h);
        if vis_bottom <= vis_top {
            continue;
        }
        let width = state.doc_width.min(view_w).max(1);
        let mut description = format!("Row {}", row + 1);
        let parsed_row = state.parsed_rows.get(row);
        let mut content = String::new();
        for column in 0..state.display_columns.len() {
            let widget_text = cell_lookup
                .get(&(row as i32, column as i32))
                .map(|child_id| describe_cell_widget(widget_states, kinds, *child_id))
                .unwrap_or_default();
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
                if !content.is_empty() {
                    content.push_str(", ");
                }
                content.push_str(&text);
            }
        }
        if !content.is_empty() {
            description.push_str(": ");
            description.push_str(&content);
        }
        let mut flags = base_flags | grid::A11Y_FLAG_CLICKABLE;
        if !state.no_selection && state.selection.contains(&row) {
            flags |= grid::A11Y_FLAG_SELECTED;
        }
        nodes.push((row as i32, description, 0, vis_top, width, vis_bottom, flags));
    }
    nodes
}

fn redraw(backend: &mut AndroidBackend, id: EltId) {
    if let Some(state) = backend.tables.get_mut(&id) {
        if state.frame_in_flight {
            state.frame_dirty = true;
            return;
        }
    } else {
        return;
    }
    let Some(host) = backend.host.clone() else {
        return;
    };
    let density = backend.density;
    let theme = host.android_theme.clone();
    let encoded = {
        let Some(state) = backend.tables.get(&id) else {
            return;
        };
        let base = &state.base;
        let width = base.width.max(1);
        let height = base.height.max(1);
        let mut canvas = GridCanvas::new(width, height);
        let bg = base.grid_background(&theme);
        canvas.fill_rect(0, 0, width, height, bg);
        canvas.push_clip(0, 0, width, height);

        let view_top = base.scroll_y;
        let view_bottom = sat_add(base.scroll_y, base.height);
        let grid_line = (density * 0.5).round().max(1.0) as i32;
        let line_color = base.grid_line_color(&theme);
        let default_fg = base.grid_text_color(&theme);

        let cell_lookup: HashMap<(i32, i32), EltId> = if state.cell_widgets.is_empty() {
            HashMap::new()
        } else {
            state
                .cell_widgets
                .values()
                .filter(|cell| cell.row >= 0 && cell.column >= 0)
                .map(|cell| ((cell.row, cell.column), cell.child_id))
                .collect()
        };
        let empty_markup = CellMarkup::default();
        for (row, bounds) in state.row_bounds.iter().enumerate() {
            let row_bottom = sat_add(bounds.top, bounds.height);
            if bounds.height <= 0 || row_bottom < view_top || bounds.top > view_bottom {
                continue;
            }
            let selected = !state.no_selection && state.selection.contains(&row);
            if selected {
                canvas.fill_rect(
                    -base.scroll_x,
                    bounds.top - base.scroll_y,
                    state.doc_width,
                    row_bottom - bounds.top,
                    base.selection_color(&theme),
                );
            }
            let parsed_cells = state.parsed_rows.get(row);
            let mut x = 0i32;
            for column in 0..state.display_columns.len() {
                let column_width = state
                    .widths
                    .get(column)
                    .copied()
                    .unwrap_or(0)
                    .max(0);
                if column_width <= 0 {
                    continue;
                }
                let markup = parsed_cells
                    .and_then(|cells| cells.get(column))
                    .unwrap_or(&empty_markup);
                let has_widget = cell_lookup.contains_key(&(row as i32, column as i32));
                let spec = &state.display_columns[column];
                base.draw_cell_markup(
                    &mut canvas,
                    &theme,
                    density,
                    (x - base.scroll_x) as f32,
                    (bounds.top - base.scroll_y) as f32,
                    column_width as f32,
                    bounds.height as f32,
                    markup,
                    spec.align,
                    state.word_wrap,
                    0.0,
                    default_fg,
                    has_widget,
                );
                let column_right = sat_add(x, column_width);
                if state.show_grid
                    && column + 1 < state.display_columns.len()
                    && column_width > 1
                {
                    canvas.fill_rect(
                        column_right - grid_line - base.scroll_x,
                        bounds.top - base.scroll_y,
                        grid_line,
                        bounds.height,
                        line_color,
                    );
                }
                x = column_right;
            }
            if state.show_grid && bounds.height > 1 {
                canvas.fill_rect(
                    -base.scroll_x,
                    row_bottom - grid_line - base.scroll_y,
                    state.doc_width,
                    grid_line,
                    line_color,
                );
            }
        }
        canvas.pop_clip();

        let header_height = if state.header_visible {
            grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
        } else {
            0
        };
        if state.header_visible && header_height > 0 {
            let header_width = state.doc_width.max(sat_add(base.scroll_x, base.width));
            canvas.fill_rect(
                0,
                0,
                header_width.max(1),
                header_height,
                base.header_background_color(&theme),
            );
            canvas.push_clip(0, 0, base.width, header_height);
            let mut x = 0i32;
            for column in 0..state.display_columns.len() {
                let column_width = state
                    .widths
                    .get(column)
                    .copied()
                    .unwrap_or(0)
                    .max(0);
                if column_width <= 0 {
                    continue;
                }
                let spec = &state.display_columns[column];
                let pad = grid::dp(density, 4.0);
                canvas.text_box(
                    (sat_add(x, pad) - base.scroll_x) as f32,
                    0.0,
                    sat_add(column_width, -grid::dp(density, 8.0)).max(1) as f32,
                    header_height as f32,
                    &spec.title,
                    spec.align,
                    false,
                    default_fg,
                    CELL_FONT_SP,
                    true,
                );
                let column_right = sat_add(x, column_width);
                if state.show_grid
                    && column + 1 < state.display_columns.len()
                    && column_width > 1
                {
                    canvas.fill_rect(
                        column_right - grid_line - base.scroll_x,
                        0,
                        grid_line,
                        header_height,
                        base.grid_line_color(&theme),
                    );
                }
                x = column_right;
            }
            if state.show_grid {
                canvas.fill_rect(
                    0,
                    (header_height - grid_line).max(0),
                    header_width.max(1),
                    grid_line,
                    base.grid_line_color(&theme),
                );
            }
            canvas.pop_clip();
        }

        base.draw_scrollbars(&mut canvas, &theme, density);
        if host.accessibility_active.load(Ordering::Relaxed) {
            let nodes = table_accessibility_nodes(
                &backend.widget_states,
                &backend.kinds,
                state,
                density,
            );
            grid::update_accessibility(&host, base.handle, base, &nodes);
        }
        let canvas_handle = base.canvas_handle;
        let encoded = canvas.encode(&base.sent_images);
        (canvas_handle, width, height, encoded)
    };
    let (canvas_handle, width, height, encoded) = encoded;
    match encoded {
        Ok((data, newly_sent)) => {
            match host.set_canvas_px(canvas_handle, width, height, data) {
                Ok(()) => {
                    if let Some(state) = backend.tables.get_mut(&id) {
                        state.frame_in_flight = true;
                        state.frame_dirty = false;
                        for (key, w, h) in newly_sent {
                            state.base.sent_images.insert(key, (w, h));
                        }
                    }
                }
                Err(err) => support::log_error(&format!("table setCanvasPx failed: {err}")),
            }
        }
        Err(err) => support::log_error(&format!("table canvas rejected: {err}")),
    }
}

pub(in crate::ports::android) fn on_frame_rejected(
    backend: &mut AndroidBackend,
    id: EltId,
    cache_miss: bool,
) {
    const MAX_RETRIES: u32 = 3;
    let Some(host) = backend.host.clone() else {
        return;
    };
    let (retry_now, retry_delay, handle) = {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        state.frame_in_flight = false;
        state.frame_dirty = true;
        state.base.sent_images.clear();
        let handle = state.base.handle;
        if cache_miss {
            state.frame_reject_streak = 0;
            (true, 0i64, handle)
        } else if state.frame_retry_scheduled {
            (false, 0i64, handle)
        } else {
            state.frame_reject_streak = state.frame_reject_streak.saturating_add(1);
            if state.frame_reject_streak <= MAX_RETRIES {
                let delay = match state.frame_reject_streak {
                    1 => 100,
                    2 => 500,
                    _ => 2000,
                };
                state.frame_retry_scheduled = true;
                (false, delay, handle)
            } else {
                (false, 0i64, handle)
            }
        }
    };
    if retry_now {
        redraw(backend, id);
    } else if retry_delay > 0 {
        let scheduled = host
            .post_ui_delayed(retry_delay, move |_env, host| {
                host.shared
                    .push_event(super::super::bridge::NativeEvent::GridRetry(handle));
                Ok(())
            })
            .is_ok();
        if !scheduled {
            if let Some(state) = backend.tables.get_mut(&id) {
                state.frame_retry_scheduled = false;
            }
        }
    }
}

pub(in crate::ports::android) fn retry_redraw(backend: &mut AndroidBackend, id: EltId) {
    let should_redraw = {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        state.frame_retry_scheduled = false;
        state.frame_dirty && !state.frame_in_flight
    };
    if should_redraw {
        redraw(backend, id);
    }
}

pub(in crate::ports::android) fn on_frame_drawn(backend: &mut AndroidBackend, id: EltId) {
    let dirty = {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        if !state.frame_in_flight {
            return;
        }
        state.frame_in_flight = false;
        state.frame_reject_streak = 0;
        let dirty = state.frame_dirty;
        state.frame_dirty = false;
        dirty
    };
    if dirty {
        redraw(backend, id);
    }
}

pub(in crate::ports::android) fn refresh_accessibility(backend: &mut AndroidBackend, id: EltId) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let density = backend.density;
    let Some(state) = backend.tables.get(&id) else {
        return;
    };
    let nodes = table_accessibility_nodes(&backend.widget_states, &backend.kinds, state, density);
    grid::update_accessibility(&host, state.base.handle, &state.base, &nodes);
}

pub(in crate::ports::android) fn clear_accessibility(backend: &mut AndroidBackend, id: EltId) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(handle) = backend.tables.get(&id).map(|state| state.base.handle) else {
        return;
    };
    grid::clear_accessibility(&host, handle);
}

fn header_column_at(state: &State, doc_x: i32) -> i32 {
    if doc_x < 0 {
        return -1;
    }
    let mut x = 0i32;
    for (i, width) in state.widths.iter().enumerate() {
        let width = (*width).max(0);
        if width > 0 && doc_x >= x && doc_x < sat_add(x, width) {
            return i as i32;
        }
        x = sat_add(x, width);
    }
    -1
}

fn hit_row_at(state: &State, density: f32, _doc_x: i32, doc_y: i32) -> i32 {
    let header = if state.header_visible {
        grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
    } else {
        0
    };
    if doc_y < header {
        return -1;
    }
    for (row, bounds) in state.row_bounds.iter().enumerate() {
        if bounds.height > 0
            && doc_y >= bounds.top
            && doc_y < sat_add(bounds.top, bounds.height)
        {
            return row as i32;
        }
    }
    -1
}

fn dispatch_selection_changed(backend: &mut AndroidBackend, id: EltId) {
    let selection = backend
        .tables
        .get(&id)
        .map(|state| state.selection.clone())
        .unwrap_or_default();
    backend.fire_event(id, Event::SelectionChanged(selection));
}

fn apply_selection_for_tap(backend: &mut AndroidBackend, id: EltId, row: usize) {
    let Some(state) = backend.tables.get_mut(&id) else {
        return;
    };
    if row >= state.parsed_rows.len() || state.no_selection {
        return;
    }
    if state.selection.len() == 1 && state.selection[0] == row {
        return;
    }
    state.selection.clear();
    state.selection.push(row);
    redraw(backend, id);
    dispatch_selection_changed(backend, id);
}

fn emit_table_single_tap(backend: &mut AndroidBackend, id: EltId, row: i32) {
    let valid = backend
        .tables
        .get(&id)
        .is_some_and(|state| row >= 0 && (row as usize) < state.parsed_rows.len());
    if !valid {
        return;
    }
    let row_usize = row as usize;
    backend.fire_event(id, Event::RowClicked(row_usize));
    apply_selection_for_tap(backend, id, row_usize);
}

fn abort_pending_single(touch: &mut TouchState) {
    touch.single_generation = touch.single_generation.wrapping_add(1);
    touch.pending_single = None;
}

fn flush_pending_single_tap(backend: &mut AndroidBackend, id: EltId) {
    let pending = {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        state.touch.single_generation = state.touch.single_generation.wrapping_add(1);
        state.touch.pending_single.take()
    };
    if let Some(pending) = pending {
        emit_table_single_tap(backend, id, pending.row);
    }
}

fn handle_table_row_tap(
    backend: &mut AndroidBackend,
    id: EltId,
    row: i32,
    down_x: f32,
    down_y: f32,
) {
    if row < 0 {
        flush_pending_single_tap(backend, id);
        return;
    }
    let Some(host) = backend.host.clone() else {
        return;
    };
    let valid = backend
        .tables
        .get(&id)
        .is_some_and(|state| (row as usize) < state.parsed_rows.len());
    if !valid {
        flush_pending_single_tap(backend, id);
        return;
    }
    let now = Instant::now();
    let timeout = Duration::from_millis(host.double_tap_timeout_ms.max(1) as u64);
    let touch_slop = (host.touch_slop_px * 2.0).max(1.0);
    let mut double = false;
    let mut previous = None;
    {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        if let Some(pending) = state.touch.pending_single.take() {
            if pending.row == row
                && now.duration_since(pending.when) <= timeout
                && (down_x - pending.down_x).abs() <= touch_slop
                && (down_y - pending.down_y).abs() <= touch_slop
            {
                state.touch.single_generation = state.touch.single_generation.wrapping_add(1);
                double = true;
            } else {
                state.touch.single_generation = state.touch.single_generation.wrapping_add(1);
                previous = Some(pending.row);
            }
        }
    }
    if let Some(previous_row) = previous {
        emit_table_single_tap(backend, id, previous_row);
    }
    if double {
        let row_usize = row as usize;
        backend.fire_event(id, Event::RowClicked(row_usize));
        backend.fire_event(id, Event::RowDoubleClicked(row_usize));
        apply_selection_for_tap(backend, id, row_usize);
        return;
    }
    let generation = {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        if row as usize >= state.parsed_rows.len() {
            return;
        }
        let generation = state.touch.single_generation.wrapping_add(1);
        state.touch.single_generation = generation;
        state.touch.pending_single = Some(PendingTap {
            generation,
            row,
            down_x,
            down_y,
            when: now,
        });
        generation
    };
    let handle = backend
        .tables
        .get(&id)
        .map(|state| state.base.handle)
        .unwrap_or(0);
    if handle != 0 {
        let delay = host.double_tap_timeout_ms.max(1);
        let _ = host.post_ui_delayed(delay, move |_env, host| {
            host.shared.push_event(super::super::bridge::NativeEvent::Touch(
                handle,
                98,
                generation as f64,
                0.0,
                0,
            ));
            Ok(())
        });
    }
}

fn record_touch_sample(touch: &mut TouchState, x: f32, y: f32, time_ms: i64) {
    if let Some((prev_t, _, _)) = touch.samples.back().copied() {
        if time_ms.saturating_sub(prev_t) > 40 {
            touch.samples.clear();
        }
    }
    touch.samples.push_back((time_ms, x, y));
    while let Some((when, _, _)) = touch.samples.front().copied() {
        if time_ms.saturating_sub(when) > 100 {
            touch.samples.pop_front();
        } else {
            break;
        }
    }
    while touch.samples.len() > 64 {
        touch.samples.pop_front();
    }
}

fn touch_velocity(touch: &TouchState) -> (f32, f32) {
    let Some((last_t, last_x, last_y)) = touch.samples.back().copied() else {
        return (0.0, 0.0);
    };
    let Some((prev_t, _, _)) = touch.samples.iter().rev().nth(1).copied() else {
        return (0.0, 0.0);
    };
    // Match Android VelocityTracker's stopped-pointer guard: sparse input
    // batches on a slow frame interval should not turn into a fling.
    if last_t.saturating_sub(prev_t) > 40 {
        return (0.0, 0.0);
    }
    let Some((first_t, first_x, first_y)) = touch.samples.front().copied() else {
        return (0.0, 0.0);
    };
    let dt = (last_t - first_t) as f32 / 1000.0;
    if dt <= 0.0001 {
        return (0.0, 0.0);
    }
    ((last_x - first_x) / dt, (last_y - first_y) / dt)
}

fn cancel_fling(touch: &mut TouchState) {
    touch.fling_generation = touch.fling_generation.wrapping_add(1);
    touch.fling_active = false;
    touch.fling_last = None;
}

fn schedule_fling_tick(host: &HostRuntime, handle: u64, generation: u64) {
    let _ = host.post_ui_delayed(16, move |_env, host| {
        host.shared
            .push_event(super::super::bridge::NativeEvent::Touch(
                handle,
                97,
                generation as f64,
                0.0,
                0,
            ));
        Ok(())
    });
}

fn start_table_fling(backend: &mut AndroidBackend, id: EltId, vx: f32, vy: f32) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let min_v = host.min_fling_velocity.max(1.0);
    let max_v = host.max_fling_velocity.max(min_v);
    if vx.abs() < min_v && vy.abs() < min_v {
        return;
    }
    let vx = vx.clamp(-max_v, max_v);
    let vy = vy.clamp(-max_v, max_v);
    let Some(state) = backend.tables.get_mut(&id) else {
        return;
    };
    if state.base.max_scroll_x <= 0 && state.base.max_scroll_y <= 0 {
        return;
    }
    state.touch.fling_generation = state.touch.fling_generation.wrapping_add(1);
    let generation = state.touch.fling_generation;
    state.touch.fling_active = true;
    state.touch.fling_vx = vx;
    state.touch.fling_vy = vy;
    state.touch.fling_last = Some(Instant::now());
    let handle = state.base.handle;
    schedule_fling_tick(&host, handle, generation);
}

fn handle_fling_tick(backend: &mut AndroidBackend, id: EltId, generation: u64) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let min_v = host.min_fling_velocity.max(1.0);
    let (changed, schedule_next, handle) = {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        if !state.touch.fling_active || state.touch.fling_generation != generation {
            return;
        }
        if !state.base.enabled {
            cancel_fling(&mut state.touch);
            return;
        }
        let now = Instant::now();
        let dt = state
            .touch
            .fling_last
            .map(|last| now.duration_since(last).as_secs_f32())
            .unwrap_or(0.016)
            .clamp(0.0, 0.5);
        state.touch.fling_last = Some(now);
        let dx = state.touch.fling_vx * dt;
        let dy = state.touch.fling_vy * dt;
        let max_x = state.base.max_scroll_x;
        let max_y = state.base.max_scroll_y;
        let changed = state.base.set_scroll_offsets(
            state.base.scroll_x as i64 + dx.round() as i64,
            state.base.scroll_y as i64 + dy.round() as i64,
        );
        let decay = (-4.2f32 * dt).exp();
        state.touch.fling_vx *= decay;
        state.touch.fling_vy *= decay;
        let blocked_x = (state.base.scroll_x <= 0 && state.touch.fling_vx < 0.0)
            || (state.base.scroll_x >= max_x && state.touch.fling_vx > 0.0);
        let blocked_y = (state.base.scroll_y <= 0 && state.touch.fling_vy < 0.0)
            || (state.base.scroll_y >= max_y && state.touch.fling_vy > 0.0);
        if blocked_x {
            state.touch.fling_vx = 0.0;
        }
        if blocked_y {
            state.touch.fling_vy = 0.0;
        }
        let stop = (state.touch.fling_vx.abs() < min_v && state.touch.fling_vy.abs() < min_v)
            || (blocked_x && blocked_y);
        if stop {
            state.touch.fling_active = false;
            state.touch.fling_last = None;
        }
        (changed, !stop, state.base.handle)
    };
    if changed {
        schedule_repaint(backend, id);
    }
    if schedule_next {
        schedule_fling_tick(&host, handle, generation);
    }
}

pub(in crate::ports::android) fn schedule_repaint(backend: &mut AndroidBackend, id: EltId) {
    backend.dirty_grids.insert(id);
}

pub(in crate::ports::android) fn flush_repaint(backend: &mut AndroidBackend, id: EltId) {
    if !backend.tables.contains_key(&id) {
        return;
    }
    update_cell_widgets(backend, id, false);
    redraw(backend, id);
}

pub(in crate::ports::android) fn handle_scroll(
    backend: &mut AndroidBackend,
    id: EltId,
    _x: i32,
    _y: i32,
    h: f32,
    v: f32,
) {
    let density = backend.density;
    let Some(state) = backend.tables.get_mut(&id) else {
        return;
    };
    if !state.base.enabled {
        return;
    }
    cancel_fling(&mut state.touch);
    let step = grid::dp(density, 48.0).max(1) as f32;
    let dx = (-(h as f64) * step as f64).round() as i64;
    let dy = (-(v as f64) * step as f64).round() as i64;
    let nx = state.base.scroll_x as i64 + dx;
    let ny = state.base.scroll_y as i64 + dy;
    if state.base.set_scroll_offsets(nx, ny) {
        schedule_repaint(backend, id);
    }
}

fn a11y_scroll_page(backend: &mut AndroidBackend, id: EltId, forward: bool) {
    let density = backend.density;
    let (changed, handle) = {
        let Some(state) = backend.tables.get_mut(&id) else {
            return;
        };
        if !state.base.enabled {
            return;
        }
        cancel_fling(&mut state.touch);
        let before_y = state.base.scroll_y;
        let before_x = state.base.scroll_x;
        if state.base.max_scroll_y > 0 {
            let header = if state.header_visible {
                grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
            } else {
                0
            };
            let page_y = (state.base.height - header).max(1);
            let dy = if forward { page_y } else { -page_y } as i64;
            state
                .base
                .set_scroll_offsets(state.base.scroll_x as i64, state.base.scroll_y as i64 + dy);
        }
        if state.base.scroll_y == before_y && state.base.max_scroll_x > 0 {
            let page_x = state.base.width.max(1);
            let dx = if forward { page_x } else { -page_x } as i64;
            state
                .base
                .set_scroll_offsets(state.base.scroll_x as i64 + dx, state.base.scroll_y as i64);
        }
        let changed = state.base.scroll_x != before_x || state.base.scroll_y != before_y;
        (changed, state.base.handle)
    };
    if changed {
        update_cell_widgets(backend, id, false);
        redraw(backend, id);
    }
    let _ = handle;
}

pub(in crate::ports::android) fn handle_accessibility_action(
    backend: &mut AndroidBackend,
    id: EltId,
    virtual_id: i32,
    action: i32,
) {
    const HEADER_ID_BASE: i32 = 0x4000_0000;
    if virtual_id == -1 {
        match action {
            grid::A11Y_ACTION_SCROLL_FORWARD => a11y_scroll_page(backend, id, true),
            grid::A11Y_ACTION_SCROLL_BACKWARD => a11y_scroll_page(backend, id, false),
            _ => {}
        }
        return;
    }
    if virtual_id >= HEADER_ID_BASE {
        let column = virtual_id - HEADER_ID_BASE;
        let valid = backend
            .tables
            .get(&id)
            .is_some_and(|state| column >= 0 && (column as usize) < state.display_columns.len());
        if action == grid::A11Y_ACTION_CLICK && valid {
            backend.fire_event(id, Event::HeaderClicked(column as usize));
        }
        return;
    }
    if virtual_id >= 0 && action == grid::A11Y_ACTION_CLICK {
        let valid = backend
            .tables
            .get(&id)
            .is_some_and(|state| (virtual_id as usize) < state.parsed_rows.len());
        if valid {
            let row = virtual_id as usize;
            backend.fire_event(id, Event::RowClicked(row));
            apply_selection_for_tap(backend, id, row);
        }
    }
}

pub(in crate::ports::android) fn handle_touch(
    backend: &mut AndroidBackend,
    id: EltId,
    action: i32,
    x: f64,
    y: f64,
    time_ms: i64,
) {
    let density = backend.density;
    let x_raw = x;
    let x = x as f32;
    let y = y as f32;
    let Some(host) = backend.host.clone() else {
        return;
    };
    if action == 97 {
        handle_fling_tick(backend, id, x_raw as u64);
        return;
    }
    if action == 98 {
        let generation = x_raw as u64;
        let pending = {
            let Some(state) = backend.tables.get_mut(&id) else {
                return;
            };
            if state
                .touch
                .pending_single
                .is_some_and(|pending| pending.generation == generation)
            {
                state.touch.pending_single.take()
            } else {
                None
            }
        };
        if let Some(pending) = pending {
            emit_table_single_tap(backend, id, pending.row);
        }
        return;
    }
    let (header_height, max_scroll_x, max_scroll_y, scroll_x, scroll_y) = {
        let Some(state) = backend.tables.get(&id) else {
            return;
        };
        (
            if state.header_visible {
                grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
            } else {
                0
            },
            state.base.max_scroll_x,
            state.base.max_scroll_y,
            state.base.scroll_x,
            state.base.scroll_y,
        )
    };
    match action {
        0 => {
            if let Some(handle) = backend.id_to_handle.get(&id).copied() {
                if !bridge::focus_within(&host, handle)
                    && !bridge::pending_focus_within(&host, handle)
                {
                    let _ = host.post_ui(move |env, host| {
                        if let Some(view) = host.view_ref(handle) {
                            let _ = api::call_bool(
                                env,
                                &view,
                                "android/view/View",
                                "requestFocus",
                                "()Z",
                                &[],
                            );
                        }
                        Ok(())
                    });
                }
            }
            let (handle, generation) = {
                let Some(state) = backend.tables.get_mut(&id) else {
                    return;
                };
                if !state.base.enabled {
                    return;
                }
                cancel_fling(&mut state.touch);
                state.touch.gesture_generation = state.touch.gesture_generation.wrapping_add(1);
                let generation = state.touch.gesture_generation;
                state.touch.active = true;
                state.touch.down_x = x;
                state.touch.down_y = y;
                state.touch.last_x = x;
                state.touch.last_y = y;
                state.touch.dragging = false;
                state.touch.moved = false;
                state.touch.long_press_fired = false;
                state.touch.header_touch = header_height > 0 && y < header_height as f32;
                state.touch.samples.clear();
                record_touch_sample(&mut state.touch, x, y, time_ms);
                (state.base.handle, generation)
            };
            if handle != 0 {
                let delay = host.long_press_timeout_ms.max(1);
                let _ = host.post_ui_delayed(delay, move |_env, host| {
                    host.shared.push_event(super::super::bridge::NativeEvent::Touch(
                        handle,
                        99,
                        generation as f64,
                        0.0,
                        0,
                    ));
                    Ok(())
                });
            }
        }
        2 => {
            let mut scrolled = false;
            let mut scrolled_id = id;
            let _ = &mut scrolled_id;
            {
                let Some(state) = backend.tables.get_mut(&id) else {
                    return;
                };
                if !state.touch.active {
                    return;
                }
                record_touch_sample(&mut state.touch, x, y, time_ms);
                let dx_abs = (x - state.touch.down_x).abs();
                let dy_abs = (y - state.touch.down_y).abs();
                let slop = host.touch_slop_px.max(1.0);
                if !state.touch.dragging && !state.touch.moved {
                    if dx_abs > slop || dy_abs > slop {
                        state.touch.moved = true;
                        state.touch.gesture_generation =
                            state.touch.gesture_generation.wrapping_add(1);
                        abort_pending_single(&mut state.touch);
                        if max_scroll_x > 0 || max_scroll_y > 0 {
                            state.touch.dragging = true;
                            state.touch.header_touch = false;
                            state.touch.last_x = state.touch.down_x;
                            state.touch.last_y = state.touch.down_y;
                        }
                    }
                }
                if state.touch.dragging {
                    let delta_x = x - state.touch.last_x;
                    let delta_y = y - state.touch.last_y;
                    state.touch.last_x = x;
                    state.touch.last_y = y;
                    let nx = state.base.scroll_x as i64 - delta_x.round() as i64;
                    let ny = state.base.scroll_y as i64 - delta_y.round() as i64;
                    scrolled = state.base.set_scroll_offsets(nx, ny);
                }
            }
            if scrolled {
                schedule_repaint(backend, id);
            }
        }
        5 | 6 => {
            let Some(state) = backend.tables.get_mut(&id) else {
                return;
            };
            if !state.touch.active {
                return;
            }
            state.touch.gesture_generation = state.touch.gesture_generation.wrapping_add(1);
            abort_pending_single(&mut state.touch);
            state.touch.moved = true;
            if action == 5 {
                state.touch.down_x = x;
                state.touch.down_y = y;
                state.touch.last_x = x;
                state.touch.last_y = y;
                state.touch.samples.clear();
                record_touch_sample(&mut state.touch, x, y, time_ms);
            }
        }
        99 => {
            let generation = x_raw as u64;
            let (down_x, down_y, header_touch, current) = {
                let Some(state) = backend.tables.get_mut(&id) else {
                    return;
                };
                if !state.base.enabled
                    || state.touch.long_press_fired
                    || state.touch.dragging
                    || state.touch.moved
                    || !state.touch.active
                    || state.touch.gesture_generation != generation
                {
                    return;
                }
                state.touch.long_press_fired = true;
                (
                    state.touch.down_x,
                    state.touch.down_y,
                    state.touch.header_touch,
                    (
                        state.base.scroll_x,
                        state.base.scroll_y,
                        state.parsed_rows.len(),
                        state.touch.down_x,
                        state.touch.down_y,
                    ),
                )
            };
            let (sx, sy, _, _, _) = current;
            let doc_x = sx as f32 + down_x;
            let doc_y = sy as f32 + down_y;
            let row = {
                let Some(state) = backend.tables.get(&id) else {
                    return;
                };
                if header_touch {
                    -1
                } else {
                    hit_row_at(state, density, doc_x as i32, doc_y as i32)
                }
            };
            let row = if row >= 0 {
                let Some(state) = backend.tables.get(&id) else {
                    return;
                };
                ((row as usize) < state.parsed_rows.len()).then_some(row as usize)
            } else {
                None
            };
            let x_dp = (doc_x / density).round() as i32;
            let y_dp = (doc_y / density).round() as i32;
            backend.fire_event(
                id,
                Event::ContextMenuRequest {
                    row,
                    x: Some(x_dp),
                    y: Some(y_dp),
                },
            );
        }
        1 | 3 => {
            let (
                was_dragging,
                moved,
                header_touch,
                active,
                long_press_fired,
                down_x,
                down_y,
                velocity,
            ) = {
                let Some(state) = backend.tables.get_mut(&id) else {
                    return;
                };
                if !state.touch.active {
                    return;
                }
                if action == 1 {
                    record_touch_sample(&mut state.touch, x, y, time_ms);
                }
                let velocity = touch_velocity(&state.touch);
                let values = (
                    state.touch.dragging,
                    state.touch.moved,
                    state.touch.header_touch,
                    state.touch.active,
                    state.touch.long_press_fired,
                    state.touch.down_x,
                    state.touch.down_y,
                    velocity,
                );
                state.touch.gesture_generation = state.touch.gesture_generation.wrapping_add(1);
                state.touch.active = false;
                state.touch.dragging = false;
                state.touch.moved = false;
                state.touch.header_touch = false;
                state.touch.long_press_fired = false;
                values
            };
            if !active {
                return;
            }
            if action == 3 {
                if let Some(state) = backend.tables.get_mut(&id) {
                    abort_pending_single(&mut state.touch);
                }
                return;
            }
            if was_dragging {
                start_table_fling(backend, id, -velocity.0, -velocity.1);
                return;
            }
            if moved || long_press_fired {
                return;
            }
            let doc_x = (x + scroll_x as f32).round() as i32;
            let doc_y = (y + scroll_y as f32).round() as i32;
            if header_touch {
                flush_pending_single_tap(backend, id);
                let column = backend
                    .tables
                    .get(&id)
                    .map(|state| header_column_at(state, doc_x))
                    .unwrap_or(-1);
                let columns = backend
                    .tables
                    .get(&id)
                    .map(|s| s.display_columns.len())
                    .unwrap_or(0);
                if column >= 0 && (column as usize) < columns {
                    backend.fire_event(id, Event::HeaderClicked(column as usize));
                }
            } else {
                let row = backend
                    .tables
                    .get(&id)
                    .map(|state| hit_row_at(state, density, doc_x, doc_y))
                    .unwrap_or(-1);
                handle_table_row_tap(backend, id, row, down_x, down_y);
            }
        }
        _ => {}
    }
}