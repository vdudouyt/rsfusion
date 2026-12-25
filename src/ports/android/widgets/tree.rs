//! Native `<Tree>` port: shared `GridCanvas` display-list rows and
//! Rust-managed collapse/selection state.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime};
use super::super::support;
use super::super::AndroidBackend;
use super::grid::{self, CellMarkup, GridBase, ALIGN_LEFT, CELL_FONT_SP, MAX_GRID_COLUMNS};
use super::grid_canvas::GridCanvas;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const INDENT_DP: f32 = 16.0;
const ARROW_SLOT_DP: f32 = 18.0;

#[derive(Clone, Debug)]
struct ColumnSpec {
    name: String,
    weight: f64,
    width: i32,
    align: i32,
}

impl Default for ColumnSpec {
    fn default() -> Self {
        Self {
            name: String::new(),
            weight: 1.0,
            width: 0,
            align: ALIGN_LEFT,
        }
    }
}

#[derive(Clone, Debug)]
struct Node {
    parsed_cells: Vec<CellMarkup>,
    depth: i32,
    top: i32,
    path_key: String,
    children: Vec<usize>,
}

#[derive(Clone, Copy)]
struct PendingTap {
    generation: u64,
    visible_row: i32,
    down_x: f32,
    down_y: f32,
    when: Instant,
}

#[derive(Default)]
struct TouchState {
    active: bool,
    down_x: f32,
    down_y: f32,
    last_x: f32,
    last_y: f32,
    dragging: bool,
    moved: bool,
    header_touch: bool,
    long_press_fired: bool,
    gesture_generation: u64,
    single_generation: u64,
    pending_single: Option<PendingTap>,
    fling_generation: u64,
    fling_active: bool,
    fling_vx: f32,
    fling_vy: f32,
    fling_last: Option<Instant>,
    samples: VecDeque<(i64, f32, f32)>,
}

pub(in crate::ports::android) struct State {
    pub(in crate::ports::android) base: GridBase,
    columns: Vec<ColumnSpec>,
    display_columns: Vec<ColumnSpec>,
    nodes: Vec<Node>,
    roots: Vec<usize>,
    visible_nodes: Vec<usize>,
    collapsed_keys: HashSet<String>,
    selected_nodes: Vec<usize>,
    selected_node_set: HashSet<usize>,
    pending_selection_top_rows: Option<Vec<usize>>,
    widest: usize,
    column_count: usize,
    widths: Vec<i32>,
    doc_width: i32,
    row_height_dp: f32,
    show_grid: bool,
    header_visible: bool,
    no_selection: bool,
    frame_in_flight: bool,
    frame_dirty: bool,
    frame_reject_streak: u32,
    frame_retry_scheduled: bool,
    touch: TouchState,
}

impl State {
    fn new(base: GridBase) -> Self {
        Self {
            base,
            columns: Vec::new(),
            display_columns: Vec::new(),
            nodes: Vec::new(),
            roots: Vec::new(),
            visible_nodes: Vec::new(),
            collapsed_keys: HashSet::new(),
            selected_nodes: Vec::new(),
            selected_node_set: HashSet::new(),
            pending_selection_top_rows: None,
            widest: 0,
            column_count: 0,
            widths: Vec::new(),
            doc_width: 0,
            row_height_dp: 44.0,
            show_grid: false,
            header_visible: true,
            no_selection: false,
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
    let window_handle = backend
        .window_of
        .get(&id)
        .and_then(|w| backend.id_to_handle.get(w).copied())
        .unwrap_or(0);
    let Some(base) =
        grid::create_grid_base(backend, handle, parent_handle, window_handle, "Tree")
    else {
        return false;
    };
    backend.trees.insert(id, State::new(base));
    true
}

pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId) {
    if let Some(state) = backend.trees.remove(&id) {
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
    let Some(state) = backend.trees.get_mut(&id) else {
        return false;
    };
    grid::apply_grid_geometry(&host, &mut state.base, handle, rect, density);
    relayout(backend, id);
    true
}

pub(super) fn query(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (200, 150),
        QueryKind::MinSizeHint => (80, 60),
    })
}

pub(in crate::ports::android) fn resize(backend: &mut AndroidBackend, id: EltId) {
    relayout(backend, id);
}

pub(in crate::ports::android) fn set_enabled(backend: &mut AndroidBackend, id: EltId, enabled: bool) {
    if let Some(state) = backend.trees.get_mut(&id) {
        state.base.enabled = enabled;
    }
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
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            state.columns.clear();
            for raw in columns {
                if state.columns.len() >= MAX_GRID_COLUMNS {
                    support::log_warn(&format!(
                        "tree column metadata truncated at {MAX_GRID_COLUMNS} columns"
                    ));
                    break;
                }
                let mut spec = ColumnSpec::default();
                if let Some(name) = raw.first() {
                    spec.name = name.clone();
                }
                if let Some(weight) = raw.get(1) {
                    if !weight.trim().is_empty() {
                        if let Ok(w) = weight.trim().parse::<f64>() {
                            if w.is_finite() && w > 0.0 {
                                spec.weight = w;
                            }
                        }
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
            state.column_count = state.columns.len().max(state.widest);
            relayout(backend, id);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let icons = support::collect_markup_icons(rows);
            let Some(state) = backend.trees.get_mut(&id) else {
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
            let old_top_rows = selected_top_rows(state);
            let mut next_nodes: Vec<Node> = Vec::new();
            let mut next_roots: Vec<usize> = Vec::new();
            let mut stack: Vec<usize> = Vec::new();
            let mut tops: Vec<i32> = Vec::new();
            let mut existing_keys: HashSet<String> = HashSet::new();
            let mut sibling_occurrences: HashMap<String, usize> = HashMap::new();
            let mut next_top = 0i32;
            let mut next_widest = 0usize;
            for raw in rows {
                let requested = raw
                    .first()
                    .and_then(|v| v.trim().parse::<i32>().ok())
                    .unwrap_or(0)
                    .max(0);
                let depth = requested.min(stack.len() as i32);
                let raw_cells = raw.get(1..).unwrap_or(&[]);
                if raw_cells.len() > next_widest {
                    next_widest = raw_cells.len().min(MAX_GRID_COLUMNS);
                }
                let parsed_cells: Vec<CellMarkup> =
                    raw_cells.iter().map(|raw| CellMarkup::parse(raw)).collect();
                let parent = if depth > 0 {
                    stack[(depth - 1) as usize] as i32
                } else {
                    -1
                };
                let top = if depth == 0 {
                    next_top
                } else {
                    tops[(depth - 1) as usize]
                };
                let normalized = parsed_cells
                    .first()
                    .map(|markup| markup.text.trim())
                    .unwrap_or("");
                let parent_key = if parent >= 0 {
                    next_nodes[parent as usize].path_key.clone()
                } else {
                    String::new()
                };
                let base_key = format!("{parent_key}\u{1f}{normalized}");
                let occurrence = *sibling_occurrences.get(&base_key).unwrap_or(&0);
                sibling_occurrences.insert(base_key.clone(), occurrence + 1);
                let path_key = format!("{base_key}\u{1e}{occurrence}");
                let index = next_nodes.len();
                next_nodes.push(Node {
                    parsed_cells,
                    depth,
                    top,
                    path_key: path_key.clone(),
                    children: Vec::new(),
                });
                if parent >= 0 {
                    next_nodes[parent as usize].children.push(index);
                } else {
                    next_roots.push(index);
                }
                while stack.len() > depth as usize {
                    stack.pop();
                }
                while tops.len() > depth as usize {
                    tops.pop();
                }
                stack.push(index);
                tops.push(top);
                if depth == 0 {
                    next_top += 1;
                }
                existing_keys.insert(path_key);
            }
            state.nodes = next_nodes;
            state.roots = next_roots;
            state.widest = next_widest;
            state.column_count = state.columns.len().max(state.widest);
            state.collapsed_keys.retain(|key| existing_keys.contains(key));
            state.selected_nodes.clear();
            state.selected_node_set.clear();
            if let Some(pending) = state.pending_selection_top_rows.take() {
                for top_row in pending {
                    if top_row < state.roots.len() {
                        let root = state.roots[top_row];
                        if state.selected_node_set.insert(root) {
                            state.selected_nodes.push(root);
                        }
                    }
                }
            } else {
                for top_row in old_top_rows {
                    if top_row < state.roots.len() {
                        let root = state.roots[top_row];
                        if state.selected_node_set.insert(root) {
                            state.selected_nodes.push(root);
                        }
                    }
                }
            }
            state.selected_nodes.sort_unstable();
            rebuild_visible_nodes(state);
            relayout(backend, id);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            if state.roots.is_empty() {
                state.selected_nodes.clear();
                state.selected_node_set.clear();
                state.pending_selection_top_rows = if rows.is_empty() {
                    None
                } else {
                    Some(rows.clone())
                };
                redraw(backend, id);
                return true;
            }
            let previous_top_rows = selected_top_rows(state);
            let preserved_descendant = has_descendant_selected(state);
            let mut desired: Vec<usize> = Vec::new();
            for &row in rows {
                if row < state.roots.len() && !desired.contains(&row) {
                    desired.push(row);
                }
            }
            desired.sort_unstable();
            state.pending_selection_top_rows = None;
            if preserved_descendant && desired == previous_top_rows {
                redraw(backend, id);
                return true;
            }
            state.selected_nodes.clear();
            state.selected_node_set.clear();
            if rows.is_empty() {
                redraw(backend, id);
                return true;
            }
            for row in desired {
                let root = state.roots[row];
                if state.selected_node_set.insert(root) {
                    state.selected_nodes.push(root);
                }
            }
            state.selected_nodes.sort_unstable();
            redraw(backend, id);
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            state.header_visible = *show;
            relayout(backend, id);
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            state.show_grid = *show;
            redraw(backend, id);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            state.row_height_dp = (*height).clamp(0, i32::MAX as i64) as f32;
            relayout(backend, id);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            state.no_selection = *no_selection;
            redraw(backend, id);
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            state.base.show_scroll_bars = *show;
            redraw(backend, id);
            true
        }
        (PropKind::WordWrap, PropValue::Bool(_)) => true,
        (PropKind::FgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            let argb = api::argb_rgb(r, g, b);
            let Some(state) = backend.trees.get_mut(&id) else {
                return false;
            };
            state.base.set_grid_text_color(argb, inherit);
            redraw(backend, id);
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            let argb = api::argb_rgb(r, g, b);
            let Some(state) = backend.trees.get_mut(&id) else {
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

fn selected_top_rows(state: &State) -> Vec<usize> {
    let mut rows: Vec<usize> = state
        .selected_nodes
        .iter()
        .filter_map(|&index| state.nodes.get(index).map(|node| node.top.max(0) as usize))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

fn has_descendant_selected(state: &State) -> bool {
    state.selected_nodes.iter().any(|&index| {
        state.nodes.get(index).is_some_and(|node| {
            node.top >= 0
                && (node.top as usize) < state.roots.len()
                && state.roots[node.top as usize] != index
        })
    })
}

fn rebuild_visible_nodes(state: &mut State) {
    let mut visible = Vec::new();
    let mut stack: Vec<usize> = state.roots.iter().rev().copied().collect();
    while let Some(index) = stack.pop() {
        visible.push(index);
        let Some(node) = state.nodes.get(index) else {
            continue;
        };
        if !node.children.is_empty() && !state.collapsed_keys.contains(&node.path_key) {
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
    }
    state.visible_nodes = visible;
}

fn row_height_px(state: &State, density: f32) -> i32 {
    sat_round_nonnegative(state.row_height_dp as f64 * density as f64)
}

fn compute_column_widths(
    specs: &[ColumnSpec],
    view_width: i32,
    count: usize,
    density: f32,
) -> Vec<i32> {
    let mut result = vec![0i32; count];
    if count == 0 {
        return result;
    }
    let has_fixed = (0..count).any(|i| specs.get(i).is_some_and(|s| s.width > 0));
    if has_fixed {
        let mut fixed_total = 0i64;
        let mut flexible = Vec::new();
        for i in 0..count {
            match specs.get(i) {
                Some(spec) if spec.width > 0 => {
                    result[i] = sat_nonnegative(grid::dp(density, spec.width as f32) as i64);
                    fixed_total = fixed_total.saturating_add(result[i] as i64);
                }
                _ => flexible.push(i),
            }
        }
        if !flexible.is_empty() {
            let remaining = ((view_width as i64) - fixed_total).clamp(0, i32::MAX as i64) as i32;
            if remaining > 0 {
                let mut total_weight = 0.0f64;
                let mut weights = Vec::with_capacity(flexible.len());
                for &index in &flexible {
                    let mut weight = specs.get(index).map(|s| s.weight).unwrap_or(1.0);
                    if !(weight > 0.0) || !weight.is_finite() {
                        weight = 1.0;
                    }
                    weights.push(weight);
                    total_weight += weight;
                }
                if !(total_weight > 0.0) {
                    total_weight = flexible.len() as f64;
                }
                let mut assigned = 0i64;
                for (i, &index) in flexible.iter().enumerate() {
                    let exact = remaining as f64 * weights[i] / total_weight;
                    let share = sat_nonnegative(exact.floor() as i64);
                    result[index] = share;
                    assigned = assigned.saturating_add(share as i64);
                }
                let extra = sat_nonnegative(((remaining as i64) - assigned).max(0));
                let last_index = *flexible.last().unwrap();
                result[last_index] = sat_add(result[last_index], extra);
            } else {
                for &index in &flexible {
                    result[index] = sat_nonnegative(grid::dp(density, 100.0) as i64);
                }
            }
        }
        let total: i64 = result.iter().map(|w| (*w).max(0) as i64).sum();
        if total <= view_width as i64 {
            let extra = sat_nonnegative(((view_width as i64) - total).max(0));
            result[count - 1] = sat_add(result[count - 1], extra);
        }
        return result;
    }
    let mut weights = vec![1.0f64; count];
    let mut total = 0.0f64;
    for i in 0..count {
        let mut weight = specs.get(i).map(|s| s.weight).unwrap_or(1.0);
        if !(weight > 0.0) || !weight.is_finite() {
            weight = 1.0;
        }
        weights[i] = weight;
        total += weight;
    }
    if !(total > 0.0) {
        total = count as f64;
    }
    let spacing = (3.0 * density).round().max(1.0) as i64;
    let min_width = grid::dp(density, 24.0) as i64;
    let min_width = min_width.max(1);
    let spacing_total = spacing.saturating_mul(count as i64);
    let usable = ((view_width as f64) - spacing_total as f64)
        .max((min_width * count as i64) as f64);
    for i in 0..count {
        let share = usable * weights[i] / total;
        result[i] = min_width.max(sat_round_nonnegative(share) as i64) as i32;
    }
    result
}

fn relayout(backend: &mut AndroidBackend, id: EltId) {
    let density = backend.density;
    let Some(state) = backend.trees.get_mut(&id) else {
        return;
    };
    let view_width = state.base.width.max(0);
    let view_height = state.base.height.max(0);
    let count = state.columns.len().max(state.widest).min(MAX_GRID_COLUMNS);
    state.column_count = count;
    let display_columns: Vec<ColumnSpec> = (0..count)
        .map(|i| state.columns.get(i).cloned().unwrap_or_default())
        .collect();
    let widths = compute_column_widths(&display_columns, view_width, count, density);
    let total: i64 = widths.iter().map(|w| (*w).max(0) as i64).sum();
    let doc_width = sat_nonnegative((view_width as i64).max(total));
    let header_height = if state.header_visible {
        grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
    } else {
        0
    };
    let row_h = row_height_px(state, density);
    let content_height = (header_height as i64)
        .saturating_add((row_h.max(0) as i64).saturating_mul(state.visible_nodes.len() as i64));
    let doc_height = sat_nonnegative((view_height as i64).max(content_height));
    state.display_columns = display_columns;
    state.widths = widths;
    state.doc_width = doc_width;
    state.base.set_grid_content_size(doc_width, doc_height);
    if let Some(host) = backend.host.clone() {
        if let Some(state) = backend.trees.get_mut(&id) {
            grid::sync_intercept_scrollable(&host, &mut state.base);
        }
    }
    redraw(backend, id);
}

fn tree_accessibility_nodes(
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
    let base_flags = if base.enabled { grid::A11Y_FLAG_ENABLED } else { 0 };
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
                    let name = spec.name.trim();
                    let description = if name.is_empty() {
                        format!("Column {}", column + 1)
                    } else {
                        format!("Column {}: {name}", column + 1)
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
    let row_h = row_height_px(state, density);
    if row_h <= 0 {
        return nodes;
    }
    let width = state.doc_width.min(view_w).max(1);
    for (visible_index, &node_index) in state.visible_nodes.iter().enumerate() {
        let Some(node) = state.nodes.get(node_index) else {
            continue;
        };
        let top = ((header_height as i64)
            .saturating_add((visible_index as i64).saturating_mul(row_h as i64))
            .saturating_sub(base.scroll_y as i64))
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        let bottom = top.saturating_add(row_h);
        if bottom <= header_height || top >= view_h {
            continue;
        }
        let vis_top = top.max(header_height).max(0);
        let vis_bottom = bottom.min(view_h);
        if vis_bottom <= vis_top {
            continue;
        }
        let mut description = format!("Row {}", visible_index + 1);
        let mut content = String::new();
        for markup in &node.parsed_cells {
            let text = if let Some(progress) = markup.progress {
                format!("{}%", (progress as f32 / 10.0).round() as i32)
            } else {
                markup.text.trim().to_string()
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
        if !state.no_selection && state.selected_node_set.contains(&node_index) {
            flags |= grid::A11Y_FLAG_SELECTED;
        }
        if !node.children.is_empty() {
            description.push_str(if state.collapsed_keys.contains(&node.path_key) {
                " (collapsed)"
            } else {
                " (expanded)"
            });
            flags |= grid::A11Y_FLAG_EXPANDABLE;
            if !state.collapsed_keys.contains(&node.path_key) {
                flags |= grid::A11Y_FLAG_EXPANDED;
            }
        }
        nodes.push((
            visible_index as i32,
            description,
            0,
            vis_top,
            width,
            vis_bottom,
            flags,
        ));
    }
    nodes
}

fn redraw(backend: &mut AndroidBackend, id: EltId) {
    if let Some(state) = backend.trees.get_mut(&id) {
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
        let Some(state) = backend.trees.get(&id) else {
            return;
        };
        let base = &state.base;
        let width = base.width.max(1);
        let height = base.height.max(1);
        let mut canvas = GridCanvas::new(width, height);
        let bg = base.grid_background(&theme);
        canvas.fill_rect(0, 0, width, height, bg);
        canvas.push_clip(0, 0, width, height);

        let empty_markup = CellMarkup::default();
        let row_h = row_height_px(state, density);
        if row_h > 0 {
            let view_top = base.scroll_y;
            let view_bottom = sat_add(base.scroll_y, base.height);
            let header_height = if state.header_visible {
                grid::dp(density, grid::HEADER_HEIGHT_DP).max(1)
            } else {
                0
            };
            let default_fg = base.grid_text_color(&theme);
            let indent_step = grid::dp(density, INDENT_DP).max(0);
            let arrow_slot = grid::dp(density, ARROW_SLOT_DP).max(0);
            for (visible_index, &node_index) in state.visible_nodes.iter().enumerate() {
                let Some(node) = state.nodes.get(node_index) else {
                    continue;
                };
                let y_long = (header_height as i64)
                    .saturating_add((visible_index as i64).saturating_mul(row_h as i64));
                let row_bottom_long = y_long.saturating_add(row_h as i64);
                if row_bottom_long <= view_top as i64 || y_long >= view_bottom as i64 {
                    continue;
                }
                let y = sat_nonnegative(y_long);
                let selected = !state.no_selection && state.selected_node_set.contains(&node_index);
                if selected {
                    canvas.fill_rect(
                        -base.scroll_x,
                        y - base.scroll_y,
                        state.doc_width,
                        row_h,
                        base.selection_color(&theme),
                    );
                } else if state.show_grid
                    && !base.has_grid_background_override()
                    && visible_index % 2 == 1
                {
                    canvas.fill_rect(
                        -base.scroll_x,
                        y - base.scroll_y,
                        state.doc_width,
                        row_h,
                        base.alternating_row_color(&theme),
                    );
                }
                let indent_base =
                    sat_nonnegative((node.depth.max(0) as i64).saturating_mul(indent_step as i64));
                let first_column_indent = sat_add(indent_base, arrow_slot);
                let mut x = 0i32;
                for column in 0..state.column_count {
                    let column_width = state.widths.get(column).copied().unwrap_or(0).max(0);
                    if column_width <= 0 {
                        continue;
                    }
                    let markup = node
                        .parsed_cells
                        .get(column)
                        .unwrap_or(&empty_markup);
                    let indent = if column == 0 { first_column_indent } else { 0 };
                    let align = state
                        .display_columns
                        .get(column)
                        .map(|s| s.align)
                        .unwrap_or(ALIGN_LEFT);
                    base.draw_cell_markup(
                        &mut canvas,
                        &theme,
                        density,
                        (x - base.scroll_x) as f32,
                        (y - base.scroll_y) as f32,
                        column_width as f32,
                        row_h as f32,
                        markup,
                        align,
                        false,
                        indent as f32,
                        default_fg,
                        false,
                    );
                    let column_right = sat_add(x, column_width);
                    if column == 0 && !node.children.is_empty() {
                        let center_x = sat_add(x, sat_add(indent_base, arrow_slot / 2));
                        let center_y = sat_add(y, row_h / 2);
                        let size = (4.5f32 * density).max(3.0);
                        let collapsed = state.collapsed_keys.contains(&node.path_key);
                        canvas.push_clip(
                            x - base.scroll_x,
                            y - base.scroll_y,
                            column_width,
                            row_h,
                        );
                        let (x1, y1, x2, y2, x3, y3) = if collapsed {
                            (
                                center_x as f32 - size * 0.55,
                                center_y as f32 - size,
                                center_x as f32 + size * 0.75,
                                center_y as f32,
                                center_x as f32 - size * 0.55,
                                center_y as f32 + size,
                            )
                        } else {
                            (
                                center_x as f32 - size,
                                center_y as f32 - size * 0.55,
                                center_x as f32 + size,
                                center_y as f32 - size * 0.55,
                                center_x as f32,
                                center_y as f32 + size * 0.75,
                            )
                        };
                        canvas.triangle(
                            x1 - base.scroll_x as f32,
                            y1 - base.scroll_y as f32,
                            x2 - base.scroll_x as f32,
                            y2 - base.scroll_y as f32,
                            x3 - base.scroll_x as f32,
                            y3 - base.scroll_y as f32,
                            default_fg,
                        );
                        canvas.pop_clip();
                    }
                    x = column_right;
                }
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
            let grid_line = (density * 0.5).round().max(1.0) as i32;
            let default_fg = base.grid_text_color(&theme);
            let mut x = 0i32;
            for column in 0..state.display_columns.len() {
                let column_width = state.widths.get(column).copied().unwrap_or(0).max(0);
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
                    &spec.name,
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
            let nodes = tree_accessibility_nodes(state, density);
            grid::update_accessibility(&host, base.handle, base, &nodes);
        }
        let canvas_handle = base.canvas_handle;
        let encoded = canvas.encode(&base.sent_images);
        (canvas_handle, width, height, encoded)
    };
    let (canvas_handle, width, height, encoded) = encoded;
    match encoded {
        Ok((data, newly_sent)) => match host.set_canvas_px(canvas_handle, width, height, data) {
            Ok(()) => {
                if let Some(state) = backend.trees.get_mut(&id) {
                    state.frame_in_flight = true;
                    state.frame_dirty = false;
                    for (key, w, h) in newly_sent {
                        state.base.sent_images.insert(key, (w, h));
                    }
                }
            }
            Err(err) => support::log_error(&format!("tree setCanvasPx failed: {err}")),
        },
        Err(err) => support::log_error(&format!("tree canvas rejected: {err}")),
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
        let Some(state) = backend.trees.get_mut(&id) else {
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
            if let Some(state) = backend.trees.get_mut(&id) {
                state.frame_retry_scheduled = false;
            }
        }
    }
}

pub(in crate::ports::android) fn retry_redraw(backend: &mut AndroidBackend, id: EltId) {
    let should_redraw = {
        let Some(state) = backend.trees.get_mut(&id) else {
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
        let Some(state) = backend.trees.get_mut(&id) else {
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
    let Some(state) = backend.trees.get(&id) else {
        return;
    };
    let nodes = tree_accessibility_nodes(state, density);
    grid::update_accessibility(&host, state.base.handle, &state.base, &nodes);
}

pub(in crate::ports::android) fn clear_accessibility(backend: &mut AndroidBackend, id: EltId) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(handle) = backend.trees.get(&id).map(|state| state.base.handle) else {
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
    let row_h = row_height_px(state, density);
    if row_h <= 0 {
        return -1;
    }
    let offset = (doc_y as i64) - (header as i64);
    if offset < 0 {
        return -1;
    }
    let row = offset / (row_h as i64);
    if row < 0 || row >= state.visible_nodes.len() as i64 {
        return -1;
    }
    row as i32
}

fn dispatch_selection_changed(backend: &mut AndroidBackend, id: EltId, rows: Vec<usize>) {
    backend.fire_event(id, Event::SelectionChanged(rows));
}

fn apply_selection_for_node(backend: &mut AndroidBackend, id: EltId, node_index: usize) {
    let Some(state) = backend.trees.get_mut(&id) else {
        return;
    };
    if node_index >= state.nodes.len() || state.no_selection {
        return;
    }
    if state.selected_nodes.len() == 1 && state.selected_nodes[0] == node_index {
        return;
    }
    state.selected_nodes.clear();
    state.selected_node_set.clear();
    state.selected_nodes.push(node_index);
    state.selected_node_set.insert(node_index);
    let rows = selected_top_rows(state);
    redraw(backend, id);
    dispatch_selection_changed(backend, id, rows);
}

fn intercept_row_tap(backend: &mut AndroidBackend, id: EltId, visible_row: i32, doc_x: i32) -> bool {
    let density = backend.density;
    let Some(state) = backend.trees.get_mut(&id) else {
        return false;
    };
    if visible_row < 0 || visible_row as usize >= state.visible_nodes.len() {
        return false;
    }
    let node_index = state.visible_nodes[visible_row as usize];
    let Some(node) = state.nodes.get(node_index).cloned() else {
        return false;
    };
    if node.children.is_empty() {
        return false;
    }
    if state.widths.first().copied().unwrap_or(0) <= 0 || doc_x < 0 || doc_x >= state.widths[0] {
        return false;
    }
    let indent_step = grid::dp(density, INDENT_DP).max(0) as i64;
    let arrow_left = (node.depth.max(0) as i64).saturating_mul(indent_step);
    let arrow_right = (state.widths[0] as i64)
        .min(arrow_left.saturating_add(grid::dp(density, ARROW_SLOT_DP + 2.0).max(0) as i64));
    if arrow_right <= arrow_left || (doc_x as i64) < arrow_left || (doc_x as i64) >= arrow_right {
        return false;
    }
    if state.collapsed_keys.contains(&node.path_key) {
        state.collapsed_keys.remove(&node.path_key);
    } else {
        state.collapsed_keys.insert(node.path_key);
    }
    rebuild_visible_nodes(state);
    relayout(backend, id);
    true
}

fn on_grid_header_tap(backend: &mut AndroidBackend, id: EltId, column: i32) {
    let valid = backend
        .trees
        .get(&id)
        .is_some_and(|s| column >= 0 && (column as usize) < s.display_columns.len());
    if valid {
        backend.fire_event(id, Event::HeaderClicked(column as usize));
    }
}

fn emit_tree_single_tap(backend: &mut AndroidBackend, id: EltId, visible_row: i32) {
    let target = {
        let Some(state) = backend.trees.get(&id) else {
            return;
        };
        if visible_row < 0 || visible_row as usize >= state.visible_nodes.len() {
            return;
        }
        let node_index = state.visible_nodes[visible_row as usize];
        let Some(node) = state.nodes.get(node_index) else {
            return;
        };
        (node_index, node.top.max(0) as usize)
    };
    apply_selection_for_node(backend, id, target.0);
    backend.fire_event(id, Event::RowClicked(target.1));
}

fn emit_tree_double_tap(backend: &mut AndroidBackend, id: EltId, visible_row: i32) {
    let target = {
        let Some(state) = backend.trees.get(&id) else {
            return;
        };
        if visible_row < 0 || visible_row as usize >= state.visible_nodes.len() {
            return;
        }
        let node_index = state.visible_nodes[visible_row as usize];
        let Some(node) = state.nodes.get(node_index) else {
            return;
        };
        (node_index, node.top.max(0) as usize)
    };
    apply_selection_for_node(backend, id, target.0);
    backend.fire_event(id, Event::RowDoubleClicked(target.1));
}

fn on_grid_empty_tap(backend: &mut AndroidBackend, id: EltId) {
    let Some(state) = backend.trees.get_mut(&id) else {
        return;
    };
    if state.no_selection || state.selected_nodes.is_empty() {
        return;
    }
    state.selected_nodes.clear();
    state.selected_node_set.clear();
    redraw(backend, id);
    dispatch_selection_changed(backend, id, Vec::new());
}

fn abort_pending_single(touch: &mut TouchState) {
    touch.single_generation = touch.single_generation.wrapping_add(1);
    touch.pending_single = None;
}

fn flush_pending_single_tap(backend: &mut AndroidBackend, id: EltId) {
    let pending = {
        let Some(state) = backend.trees.get_mut(&id) else {
            return;
        };
        state.touch.single_generation = state.touch.single_generation.wrapping_add(1);
        state.touch.pending_single.take()
    };
    if let Some(pending) = pending {
        emit_tree_single_tap(backend, id, pending.visible_row);
    }
}

fn handle_tree_row_tap(
    backend: &mut AndroidBackend,
    id: EltId,
    visible_row: i32,
    doc_x: i32,
    down_x: f32,
    down_y: f32,
) {
    if visible_row < 0 {
        flush_pending_single_tap(backend, id);
        on_grid_empty_tap(backend, id);
        return;
    }
    if intercept_row_tap(backend, id, visible_row, doc_x) {
        return;
    }
    let Some(host) = backend.host.clone() else {
        return;
    };
    let valid = backend.trees.get(&id).is_some_and(|state| {
        (visible_row as usize) < state.visible_nodes.len()
    });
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
        let Some(state) = backend.trees.get_mut(&id) else {
            return;
        };
        if let Some(pending) = state.touch.pending_single.take() {
            if pending.visible_row == visible_row
                && now.duration_since(pending.when) <= timeout
                && (down_x - pending.down_x).abs() <= touch_slop
                && (down_y - pending.down_y).abs() <= touch_slop
            {
                state.touch.single_generation = state.touch.single_generation.wrapping_add(1);
                double = true;
            } else {
                state.touch.single_generation = state.touch.single_generation.wrapping_add(1);
                previous = Some(pending.visible_row);
            }
        }
    }
    if let Some(previous_row) = previous {
        emit_tree_single_tap(backend, id, previous_row);
    }
    if double {
        emit_tree_double_tap(backend, id, visible_row);
        return;
    }
    let generation = {
        let Some(state) = backend.trees.get_mut(&id) else {
            return;
        };
        if visible_row as usize >= state.visible_nodes.len() {
            return;
        }
        let generation = state.touch.single_generation.wrapping_add(1);
        state.touch.single_generation = generation;
        state.touch.pending_single = Some(PendingTap {
            generation,
            visible_row,
            down_x,
            down_y,
            when: now,
        });
        generation
    };
    let handle = backend
        .trees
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

fn start_tree_fling(backend: &mut AndroidBackend, id: EltId, vx: f32, vy: f32) {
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
    let Some(state) = backend.trees.get_mut(&id) else {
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
        let Some(state) = backend.trees.get_mut(&id) else {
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
    if backend.trees.contains_key(&id) {
        redraw(backend, id);
    }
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
    let Some(state) = backend.trees.get_mut(&id) else {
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
    let changed = {
        let Some(state) = backend.trees.get_mut(&id) else {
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
        state.base.scroll_x != before_x || state.base.scroll_y != before_y
    };
    if changed {
        redraw(backend, id);
    }
}

fn toggle_node_collapse(backend: &mut AndroidBackend, id: EltId, node_index: usize, expand: bool) {
    let changed = {
        let Some(state) = backend.trees.get_mut(&id) else {
            return;
        };
        let Some(node) = state.nodes.get(node_index) else {
            return;
        };
        if node.children.is_empty() {
            return;
        }
        let collapsed = state.collapsed_keys.contains(&node.path_key);
        if expand && !collapsed {
            return;
        }
        if !expand && collapsed {
            return;
        }
        if expand {
            state.collapsed_keys.remove(&node.path_key);
        } else {
            state.collapsed_keys.insert(node.path_key.clone());
        }
        rebuild_visible_nodes(state);
        true
    };
    if changed {
        relayout(backend, id);
    }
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
            .trees
            .get(&id)
            .is_some_and(|state| column >= 0 && (column as usize) < state.display_columns.len());
        if action == grid::A11Y_ACTION_CLICK && valid {
            backend.fire_event(id, Event::HeaderClicked(column as usize));
        }
        return;
    }
    if virtual_id < 0 {
        return;
    }
    let node = backend.trees.get(&id).and_then(|state| {
        let index = *state.visible_nodes.get(virtual_id as usize)?;
        state.nodes.get(index).map(|node| (index, node.top.max(0) as usize))
    });
    let Some((node_index, top)) = node else {
        return;
    };
    match action {
        grid::A11Y_ACTION_CLICK => {
            apply_selection_for_node(backend, id, node_index);
            backend.fire_event(id, Event::RowClicked(top));
        }
        grid::A11Y_ACTION_EXPAND => toggle_node_collapse(backend, id, node_index, true),
        grid::A11Y_ACTION_COLLAPSE => toggle_node_collapse(backend, id, node_index, false),
        _ => {}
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
            let Some(state) = backend.trees.get_mut(&id) else {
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
            emit_tree_single_tap(backend, id, pending.visible_row);
        }
        return;
    }
    let (header_height, max_scroll_x, max_scroll_y, scroll_x, scroll_y) = {
        let Some(state) = backend.trees.get(&id) else {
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
                let Some(state) = backend.trees.get_mut(&id) else {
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
            {
                let Some(state) = backend.trees.get_mut(&id) else {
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
            let Some(state) = backend.trees.get_mut(&id) else {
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
            let (down_x, down_y, header_touch) = {
                let Some(state) = backend.trees.get_mut(&id) else {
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
                )
            };
            let (sx, sy) = backend
                .trees
                .get(&id)
                .map(|state| (state.base.scroll_x, state.base.scroll_y))
                .unwrap_or((0, 0));
            let doc_x = sx as f32 + down_x;
            let doc_y = sy as f32 + down_y;
            let top = if header_touch {
                None
            } else {
                let Some(state) = backend.trees.get(&id) else {
                    return;
                };
                let row = hit_row_at(state, density, doc_x as i32, doc_y as i32);
                if row >= 0 && (row as usize) < state.visible_nodes.len() {
                    let node_index = state.visible_nodes[row as usize];
                    state.nodes.get(node_index).map(|node| node.top.max(0) as usize)
                } else {
                    None
                }
            };
            let x_dp = (doc_x / density).round() as i32;
            let y_dp = (doc_y / density).round() as i32;
            backend.fire_event(
                id,
                Event::ContextMenuRequest {
                    row: top,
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
                let Some(state) = backend.trees.get_mut(&id) else {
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
                if let Some(state) = backend.trees.get_mut(&id) {
                    abort_pending_single(&mut state.touch);
                }
                return;
            }
            if was_dragging {
                start_tree_fling(backend, id, -velocity.0, -velocity.1);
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
                    .trees
                    .get(&id)
                    .map(|state| header_column_at(state, doc_x))
                    .unwrap_or(-1);
                on_grid_header_tap(backend, id, column);
                return;
            }
            let row = backend
                .trees
                .get(&id)
                .map(|state| hit_row_at(state, density, doc_x, doc_y))
                .unwrap_or(-1);
            handle_tree_row_tap(backend, id, row, doc_x, down_x, down_y);
        }
        _ => {}
    }
}