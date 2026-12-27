//! Native `<Tree>` port: shared `GridCanvas` display-list rows and
//! Rust-managed collapse/selection state.

use super::super::support::{self, guard_if, guard_some, guard_some_ret, if_some, when};
use super::super::AndroidBackend;
use super::grid::{self, CellMarkup, GridBase, ALIGN_LEFT, MAX_GRID_COLUMNS};
use super::grid_core::{self, GridCore};
use super::grid_canvas::GridCanvas;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

const INDENT_DP: f32 = 16.0;
const ARROW_SLOT_DP: f32 = 18.0;

#[derive(Clone, Debug)]
struct ColumnSpec { name: String, weight: f64, width: i32, align: i32, }

impl Default for ColumnSpec {
    fn default() -> Self { Self { name: String::new(), weight: 1.0, width: 0, align: ALIGN_LEFT, } }
}

#[derive(Clone, Debug)]
struct Node { parsed_cells: Vec<CellMarkup>, depth: i32, top: i32, path_key: String, children: Vec<usize>, }

pub(in crate::ports::android) struct State {
    pub(in crate::ports::android) core: GridCore, columns: Vec<ColumnSpec>, display_columns: Vec<ColumnSpec>,
    nodes: Vec<Node>, roots: Vec<usize>, visible_nodes: Vec<usize>, collapsed_keys: HashSet<String>,
    selected_nodes: Vec<usize>, selected_node_set: HashSet<usize>, pending_selection_top_rows: Option<Vec<usize>>,
    widest: usize, column_count: usize,
}

impl State {
    fn new(base: GridBase) -> Self {
        Self {
            core: GridCore::new(base, false), columns: Vec::new(), display_columns: Vec::new(), nodes: Vec::new(),
            roots: Vec::new(), visible_nodes: Vec::new(), collapsed_keys: HashSet::new(), selected_nodes: Vec::new(),
            selected_node_set: HashSet::new(), pending_selection_top_rows: None, widest: 0, column_count: 0,
        }
    }
}

grid_core::grid_lifecycle!(trees);

pub(super) fn create(backend: &mut AndroidBackend, id: EltId, handle: u64, parent_handle: Option<u64>) -> bool {
    let window_handle = backend.window_of.get(&id).and_then(|w| backend.id_to_handle.get(w).copied()).unwrap_or(0);
    guard_some!(base = grid::create_grid_base(backend, handle, parent_handle, window_handle, "Tree"));
    backend.trees.insert(id, State::new(base));
    true
}









pub(in crate::ports::android) fn set_enabled(backend: &mut AndroidBackend, id: EltId, enabled: bool) {
    if_some!(state = backend.trees.get_mut(&id), state.core.base.enabled = enabled;);
    redraw(backend, id);
}

pub(in crate::ports::android) fn apply(backend: &mut AndroidBackend, id: EltId, _handle: u64, prop: PropKind,
    value: &PropValue) -> bool {
    let common = backend.trees.get_mut(&id)
        .and_then(|state| grid_core::apply_common_property(&mut state.core, prop, value));
    if let Some(edit) = common {
        match edit {
            grid_core::CommonEdit::Relayout => relayout(backend, id),
            grid_core::CommonEdit::Redraw => redraw(backend, id),
            grid_core::CommonEdit::RedrawWithCells => redraw(backend, id),
        }
        return true;
    }
    match (prop, value) {
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            guard_some!(state = backend.trees.get_mut(&id));
            state.columns.clear();
            for raw in columns {
                if state.columns.len() >= MAX_GRID_COLUMNS {
                    support::log_warn(&format!("tree column metadata truncated at {MAX_GRID_COLUMNS} columns"));
                    break;
                }
                let mut spec = ColumnSpec::default();
                if_some!(name = raw.first(), spec.name = name.clone(););
                if let Some(weight) = raw.get(1) {
                    if !weight.trim().is_empty() {
                        if let Ok(w) = weight.trim().parse::<f64>() {
                            when!(w.is_finite() && w > 0.0, spec.weight = w;);
                        }
                    }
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
            state.column_count = state.columns.len().max(state.widest);
            relayout(backend, id);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let icons = support::collect_markup_icons(rows);
            guard_some!(state = backend.trees.get_mut(&id));
            let mut decoded_icons = HashMap::new();
            for (name, bytes) in icons {
                if_some!(image = decode_icon(bytes), decoded_icons.insert(name, image););
            }
            state.core.base.icons = decoded_icons;
            grid::sync_sent_images_with_icons(&mut state.core.base);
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
                let requested = raw.first().and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(0).max(0);
                let depth = requested.min(stack.len() as i32);
                let raw_cells = raw.get(1..).unwrap_or(&[]);
                when!(raw_cells.len() > next_widest, next_widest = raw_cells.len().min(MAX_GRID_COLUMNS););
                let parsed_cells: Vec<CellMarkup> = raw_cells.iter().map(|raw| CellMarkup::parse(raw)).collect();
                let parent = if depth > 0 { stack[(depth - 1) as usize] as i32 } else { -1 };
                let top = if depth == 0 { next_top } else { tops[(depth - 1) as usize] };
                let normalized = parsed_cells.first().map(|markup| markup.text.trim()).unwrap_or("");
                let parent_key = if parent >= 0 { next_nodes[parent as usize].path_key.clone() } else { String::new() };
                let base_key = format!("{parent_key}\u{1f}{normalized}");
                let occurrence = *sibling_occurrences.get(&base_key).unwrap_or(&0);
                sibling_occurrences.insert(base_key.clone(), occurrence + 1);
                let path_key = format!("{base_key}\u{1e}{occurrence}");
                let index = next_nodes.len();
                next_nodes.push(Node {
                    parsed_cells, depth, top, path_key: path_key.clone(), children: Vec::new(),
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
                when!(depth == 0, next_top += 1;);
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
                        when!(state.selected_node_set.insert(root), state.selected_nodes.push(root););
                    }
                }
            } else {
                for top_row in old_top_rows {
                    if top_row < state.roots.len() {
                        let root = state.roots[top_row];
                        when!(state.selected_node_set.insert(root), state.selected_nodes.push(root););
                    }
                }
            }
            state.selected_nodes.sort_unstable();
            rebuild_visible_nodes(state);
            relayout(backend, id);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            guard_some!(state = backend.trees.get_mut(&id));
            if state.roots.is_empty() {
                state.selected_nodes.clear();
                state.selected_node_set.clear();
                state.pending_selection_top_rows = if rows.is_empty() { None } else { Some(rows.clone()) };
                redraw(backend, id);
                return true;
            }
            let previous_top_rows = selected_top_rows(state);
            let preserved_descendant = has_descendant_selected(state);
            let mut desired: Vec<usize> = Vec::new();
            for &row in rows {
                when!(row < state.roots.len() && !desired.contains(&row), desired.push(row););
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
                when!(state.selected_node_set.insert(root), state.selected_nodes.push(root););
            }
            state.selected_nodes.sort_unstable();
            redraw(backend, id);
            true
        }
        (PropKind::WordWrap, PropValue::Bool(_)) => true, _ => false,
    }
}

fn decode_icon(bytes: &'static [u8]) -> Option<crate::canvas::RgbaImage> { grid::decode_icon_png(bytes) }

fn selected_top_rows(state: &State) -> Vec<usize> {
    let mut rows: Vec<usize> = state.selected_nodes.iter()
        .filter_map(|&index| state.nodes.get(index).map(|node| node.top.max(0) as usize)).collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

fn has_descendant_selected(state: &State) -> bool {
    state.selected_nodes.iter().any(|&index| {
        state.nodes.get(index).is_some_and(|node| {
            node.top >= 0 && (node.top as usize) < state.roots.len() && state.roots[node.top as usize] != index
        })
    })
}

fn rebuild_visible_nodes(state: &mut State) {
    let mut visible = Vec::new();
    let mut stack: Vec<usize> = state.roots.iter().rev().copied().collect();
    while let Some(index) = stack.pop() {
        visible.push(index);
        guard_some_ret!(node = state.nodes.get(index), continue);
        if !node.children.is_empty() && !state.collapsed_keys.contains(&node.path_key) {
            node.children.iter().rev().into_iter().for_each(|&child| { stack.push(child); });
        }
    }
    state.visible_nodes = visible;
}



fn compute_column_widths(specs: &[ColumnSpec], view_width: i32, count: usize, density: f32) -> Vec<i32> {
    let mut result = vec![0i32; count];
    guard_if!(count == 0, result);
    let has_fixed = (0..count).any(|i| specs.get(i).is_some_and(|s| s.width > 0));
    if has_fixed {
        let mut fixed_total = 0i64;
        let mut flexible = Vec::new();
        for i in 0..count {
            match specs.get(i) {
                Some(spec) if spec.width > 0 => {
                    result[i] = grid_core::sat_nonnegative(grid::dp(density, spec.width as f32) as i64);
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
                    when!(!(weight > 0.0) || !weight.is_finite(), weight = 1.0;);
                    weights.push(weight);
                    total_weight += weight;
                }
                when!(!(total_weight > 0.0), total_weight = flexible.len() as f64;);
                let mut assigned = 0i64;
                for (i, &index) in flexible.iter().enumerate() {
                    let exact = remaining as f64 * weights[i] / total_weight;
                    let share = grid_core::sat_nonnegative(exact.floor() as i64);
                    result[index] = share;
                    assigned = assigned.saturating_add(share as i64);
                }
                let extra = grid_core::sat_nonnegative(((remaining as i64) - assigned).max(0));
                let last_index = *flexible.last().unwrap();
                result[last_index] = grid_core::sat_add(result[last_index], extra);
            } else {
                for &index in &flexible {
                    result[index] = grid_core::sat_nonnegative(grid::dp(density, 100.0) as i64);
                }
            }
        }
        let total: i64 = result.iter().map(|w| (*w).max(0) as i64).sum();
        if total <= view_width as i64 {
            let extra = grid_core::sat_nonnegative(((view_width as i64) - total).max(0));
            result[count - 1] = grid_core::sat_add(result[count - 1], extra);
        }
        return result;
    }
    let mut weights = vec![1.0f64; count];
    let mut total = 0.0f64;
    for i in 0..count {
        let mut weight = specs.get(i).map(|s| s.weight).unwrap_or(1.0);
        when!(!(weight > 0.0) || !weight.is_finite(), weight = 1.0;);
        weights[i] = weight;
        total += weight;
    }
    when!(!(total > 0.0), total = count as f64;);
    let spacing = (3.0 * density).round().max(1.0) as i64;
    let min_width = grid::dp(density, 24.0) as i64;
    let min_width = min_width.max(1);
    let spacing_total = spacing.saturating_mul(count as i64);
    let usable = ((view_width as f64) - spacing_total as f64).max((min_width * count as i64) as f64);
    for i in 0..count {
        let share = usable * weights[i] / total;
        result[i] = min_width.max(grid_core::sat_round_nonnegative(share) as i64) as i32;
    }
    result
}

fn relayout(backend: &mut AndroidBackend, id: EltId) {
    let density = backend.density;
    guard_some!(state = backend.trees.get_mut(&id));
    let view_width = state.core.base.width.max(0);
    let view_height = state.core.base.height.max(0);
    let count = state.columns.len().max(state.widest).min(MAX_GRID_COLUMNS);
    state.column_count = count;
    let display_columns: Vec<ColumnSpec> = (0..count).map(|i| state.columns.get(i).cloned().unwrap_or_default())
        .collect();
    let widths = compute_column_widths(&display_columns, view_width, count, density);
    let total: i64 = widths.iter().map(|w| (*w).max(0) as i64).sum();
    let doc_width = grid_core::sat_nonnegative((view_width as i64).max(total));
    let header_height = if state.core.header_visible { grid::dp(density, grid::HEADER_HEIGHT_DP).max(1) } else { 0 };
    let row_h = state.core.row_height_px(density);
    let content_height = (header_height as i64)
        .saturating_add((row_h.max(0) as i64).saturating_mul(state.visible_nodes.len() as i64));
    let doc_height = grid_core::sat_nonnegative((view_height as i64).max(content_height));
    state.display_columns = display_columns;
    state.core.widths = widths;
    state.core.doc_width = doc_width;
    state.core.base.set_grid_content_size(doc_width, doc_height);
    if let Some(host) = backend.host.clone() {
        if_some!(state = backend.trees.get_mut(&id), grid::sync_intercept_scrollable(&host, &mut state.core.base););
    }
    redraw(backend, id);
}

fn tree_accessibility_nodes(state: &State, density: f32) -> Vec<(i32, String, i32, i32, i32, i32, i32)> {
    let base = &state.core.base;
    let view_w = base.width.max(0);
    let view_h = base.height.max(0);
    guard_if!(view_w <= 0 || view_h <= 0, Vec::new());
    let header_height = if state.core.header_visible { grid::dp(density, grid::HEADER_HEIGHT_DP).max(1) } else { 0 };
    let base_flags = if base.enabled { grid::A11Y_FLAG_ENABLED } else { 0 };
    let mut nodes = grid_core::header_accessibility(&state.core, density, state.display_columns.len(),
        |column| &state.display_columns[column].name);
    let row_h = state.core.row_height_px(density);
    guard_if!(row_h <= 0, nodes);
    let width = state.core.doc_width.min(view_w).max(1);
    for (visible_index, &node_index) in state.visible_nodes.iter().enumerate() {
        guard_some_ret!(node = state.nodes.get(node_index), continue);
        let top = ((header_height as i64).saturating_add((visible_index as i64).saturating_mul(row_h as i64))
            .saturating_sub(base.scroll_y as i64)).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        let bottom = top.saturating_add(row_h);
        guard_if!(bottom <= header_height || top >= view_h, continue);
        let vis_top = top.max(header_height).max(0);
        let vis_bottom = bottom.min(view_h);
        guard_if!(vis_bottom <= vis_top, continue);
        let mut description = format!("Row {}", visible_index + 1);
        let mut content = String::new();
        for markup in &node.parsed_cells {
            let text = if let Some(progress) = markup.progress {
                format!("{}%", (progress as f32 / 10.0).round() as i32)
            } else {
                markup.text.trim().to_string()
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
        when!(!state.core.no_selection && state.selected_node_set.contains(&node_index),
            flags |= grid::A11Y_FLAG_SELECTED;);
        if !node.children.is_empty() {
            description.push_str(if state.collapsed_keys.contains(&node.path_key) { " (collapsed)" } else {
                " (expanded)"
            });
            flags |= grid::A11Y_FLAG_EXPANDABLE;
            when!(!state.collapsed_keys.contains(&node.path_key), flags |= grid::A11Y_FLAG_EXPANDED;);
        }
        nodes.push((visible_index as i32, description, 0, vis_top, width, vis_bottom, flags));
    }
    nodes
}

fn redraw(backend: &mut AndroidBackend, id: EltId) {
    let should_draw = backend.trees.get_mut(&id).is_some_and(|state| state.core.begin_draw());
    guard_if!(!should_draw);
    guard_some!(host = backend.host.clone());
    let density = backend.density;
    let theme = host.android_theme.clone();
    let (width, height, encoded) = {
        guard_some!(state = backend.trees.get(&id));
        let base = &state.core.base;
        let width = base.width.max(1);
        let height = base.height.max(1);
        let mut canvas = GridCanvas::new(width, height);
        canvas.fill_rect(0, 0, width, height, base.grid_background(&theme));
        canvas.push_clip(0, 0, width, height);
        let empty_markup = CellMarkup::default();
        let row_h = state.core.row_height_px(density);
        if row_h > 0 {
            let view_top = base.scroll_y;
            let view_bottom = grid_core::sat_add(base.scroll_y, base.height);
            let header_height = state.core.header_height(density);
            let default_fg = base.grid_text_color(&theme);
            let indent_step = grid::dp(density, INDENT_DP).max(0);
            let arrow_slot = grid::dp(density, ARROW_SLOT_DP).max(0);
            for (visible_index, &node_index) in state.visible_nodes.iter().enumerate() {
                guard_some_ret!(node = state.nodes.get(node_index), continue);
                let y_long = (header_height as i64).saturating_add((visible_index as i64).saturating_mul(row_h as i64));
                let row_bottom_long = y_long.saturating_add(row_h as i64);
                guard_if!(row_bottom_long <= view_top as i64 || y_long >= view_bottom as i64, continue);
                let y = grid_core::sat_nonnegative(y_long);
                let selected = !state.core.no_selection && state.selected_node_set.contains(&node_index);
                if selected {
                    canvas.fill_rect(-base.scroll_x, y - base.scroll_y, state.core.doc_width, row_h,
                        base.selection_color(&theme));
                } else if state.core.show_grid && !base.has_grid_background_override() && visible_index % 2 == 1
                {
                    canvas.fill_rect(-base.scroll_x, y - base.scroll_y, state.core.doc_width, row_h,
                        base.alternating_row_color(&theme));
                }
                let indent_base = grid_core::sat_nonnegative(
                    (node.depth.max(0) as i64).saturating_mul(indent_step as i64));
                let first_column_indent = grid_core::sat_add(indent_base, arrow_slot);
                let mut x = 0i32;
                for column in 0..state.column_count {
                    let column_width = state.core.widths.get(column).copied().unwrap_or(0).max(0);
                    guard_if!(column_width <= 0, continue);
                    let markup = node.parsed_cells.get(column).unwrap_or(&empty_markup);
                    let indent = if column == 0 { first_column_indent } else { 0 };
                    let align = state.display_columns.get(column).map(|spec| spec.align).unwrap_or(ALIGN_LEFT);
                    base.draw_cell_markup(&mut canvas, &theme, density, (x - base.scroll_x) as f32,
                        (y - base.scroll_y) as f32, column_width as f32, row_h as f32, markup, align, false,
                        indent as f32, default_fg, false);
                    let column_right = grid_core::sat_add(x, column_width);
                    if column == 0 && !node.children.is_empty() {
                        let center_x = grid_core::sat_add(x, grid_core::sat_add(indent_base, arrow_slot / 2));
                        let center_y = grid_core::sat_add(y, row_h / 2);
                        let size = (4.5f32 * density).max(3.0);
                        let collapsed = state.collapsed_keys.contains(&node.path_key);
                        canvas.push_clip(x - base.scroll_x, y - base.scroll_y, column_width, row_h);
                        let (x1, y1, x2, y2, x3, y3) = if collapsed {
                            (center_x as f32 - size * 0.55, center_y as f32 - size, center_x as f32 + size * 0.75,
                                center_y as f32, center_x as f32 - size * 0.55, center_y as f32 + size)
                        } else {
                            (center_x as f32 - size, center_y as f32 - size * 0.55, center_x as f32 + size,
                                center_y as f32 - size * 0.55, center_x as f32, center_y as f32 + size * 0.75)
                        };
                        canvas.triangle(x1 - base.scroll_x as f32, y1 - base.scroll_y as f32, x2 - base.scroll_x as f32,
                            y2 - base.scroll_y as f32, x3 - base.scroll_x as f32, y3 - base.scroll_y as f32,
                            default_fg);
                        canvas.pop_clip();
                    }
                    x = column_right;
                }
            }
        }
        canvas.pop_clip();
        grid_core::draw_header(&mut canvas, &state.core, &theme, density, state.display_columns.len(), |column| {
                let spec = &state.display_columns[column];
                (&spec.name, spec.align)
            });
        base.draw_scrollbars(&mut canvas, &theme, density);
        if host.accessibility_active.load(Ordering::Relaxed) {
            let nodes = tree_accessibility_nodes(state, density);
            grid::update_accessibility(&host, base.handle, base, &nodes);
        }
        (width, height, canvas.encode(&base.sent_images))
    };
    if_some!(state = backend.trees.get_mut(&id),
        grid_core::deliver_frame(&host, &mut state.core, width, height, encoded, "tree"););
}







pub(in crate::ports::android) fn refresh_accessibility(backend: &mut AndroidBackend, id: EltId) {
    guard_some!(host = backend.host.clone());
    let density = backend.density;
    guard_some!(state = backend.trees.get(&id));
    let nodes = tree_accessibility_nodes(state, density);
    grid::update_accessibility(&host, state.core.base.handle, &state.core.base, &nodes);
}





fn hit_row_at(state: &State, density: f32, _doc_x: i32, doc_y: i32) -> i32 {
    let header = state.core.header_height(density);
    guard_if!(doc_y < header, -1);
    let row_h = state.core.row_height_px(density);
    guard_if!(row_h <= 0, -1);
    let offset = (doc_y as i64) - (header as i64);
    guard_if!(offset < 0, -1);
    let row = offset / (row_h as i64);
    if row < 0 || row >= state.visible_nodes.len() as i64 { -1 } else { row as i32 }
}

fn apply_selection_for_node(backend: &mut AndroidBackend, id: EltId, node_index: usize) {
    guard_some!(state = backend.trees.get_mut(&id));
    guard_if!(node_index >= state.nodes.len() || state.core.no_selection);
    guard_if!(state.selected_nodes.len() == 1 && state.selected_nodes[0] == node_index);
    state.selected_nodes.clear();
    state.selected_node_set.clear();
    state.selected_nodes.push(node_index);
    state.selected_node_set.insert(node_index);
    let rows = selected_top_rows(state);
    redraw(backend, id);
    backend.fire_event(id, Event::SelectionChanged(rows));
}

fn intercept_row_tap(backend: &mut AndroidBackend, id: EltId, visible_row: i32, doc_x: i32) -> bool {
    let density = backend.density;
    guard_some!(state = backend.trees.get_mut(&id));
    guard_if!(visible_row < 0 || visible_row as usize >= state.visible_nodes.len(), false);
    let node_index = state.visible_nodes[visible_row as usize];
    guard_some!(node = state.nodes.get(node_index).cloned());
    guard_if!(node.children.is_empty(), false);
    guard_if!(state.core.widths.first().copied().unwrap_or(0) <= 0 || doc_x < 0 || doc_x >= state.core.widths[0], false);
    let indent_step = grid::dp(density, INDENT_DP).max(0) as i64;
    let arrow_left = (node.depth.max(0) as i64).saturating_mul(indent_step);
    let arrow_right = (state.core.widths[0] as i64)
        .min(arrow_left.saturating_add(grid::dp(density, ARROW_SLOT_DP + 2.0).max(0) as i64));
    guard_if!(arrow_right <= arrow_left || (doc_x as i64) < arrow_left || (doc_x as i64) >= arrow_right, false);
    if state.collapsed_keys.contains(&node.path_key) {
        state.collapsed_keys.remove(&node.path_key);
    } else {
        state.collapsed_keys.insert(node.path_key);
    }
    rebuild_visible_nodes(state);
    relayout(backend, id);
    true
}



fn emit_tree_single_tap(backend: &mut AndroidBackend, id: EltId, visible_row: i32) {
    let target = {
        guard_some!(state = backend.trees.get(&id));
        guard_if!(visible_row < 0 || visible_row as usize >= state.visible_nodes.len());
        let node_index = state.visible_nodes[visible_row as usize];
        guard_some!(node = state.nodes.get(node_index));
        (node_index, node.top.max(0) as usize)
    };
    apply_selection_for_node(backend, id, target.0);
    backend.fire_event(id, Event::RowClicked(target.1));
}

fn emit_tree_double_tap(backend: &mut AndroidBackend, id: EltId, visible_row: i32) {
    let target = {
        guard_some!(state = backend.trees.get(&id));
        guard_if!(visible_row < 0 || visible_row as usize >= state.visible_nodes.len());
        let node_index = state.visible_nodes[visible_row as usize];
        guard_some!(node = state.nodes.get(node_index));
        (node_index, node.top.max(0) as usize)
    };
    apply_selection_for_node(backend, id, target.0);
    backend.fire_event(id, Event::RowDoubleClicked(target.1));
}

fn on_grid_empty_tap(backend: &mut AndroidBackend, id: EltId) {
    guard_some!(state = backend.trees.get_mut(&id));
    guard_if!(state.core.no_selection || state.selected_nodes.is_empty());
    state.selected_nodes.clear();
    state.selected_node_set.clear();
    redraw(backend, id);
    backend.fire_event(id, Event::SelectionChanged(Vec::new()));
}
fn handle_tree_row_tap(backend: &mut AndroidBackend, id: EltId, visible_row: i32, doc_x: i32, down_x: f32, down_y: f32,
) {
    if visible_row < 0 {
        flush_pending_single_tap(backend, id);
        on_grid_empty_tap(backend, id);
        return;
    }
    guard_if!(intercept_row_tap(backend, id, visible_row, doc_x));
    guard_some!(host = backend.host.clone());
    let valid = backend.trees.get(&id).is_some_and(|state| (visible_row as usize) < state.visible_nodes.len());
    if !valid {
        flush_pending_single_tap(backend, id);
        return;
    }
    let decision = {
        guard_some!(state = backend.trees.get_mut(&id));
        grid_core::classify_tap(&mut state.core, &host, visible_row, down_x, down_y)
    };
    if_some!(previous_row = decision.previous, emit_tree_single_tap(backend, id, previous_row););
    if decision.double {
        emit_tree_double_tap(backend, id, visible_row);
        return;
    }
    if_some!(state = backend.trees.get_mut(&id),
        grid_core::schedule_single_tap(&mut state.core, &host, visible_row, down_x, down_y););
}
pub(in crate::ports::android) fn flush_repaint(backend: &mut AndroidBackend, id: EltId) {
    when!(backend.trees.contains_key(&id), redraw(backend, id););
}
fn toggle_node_collapse(backend: &mut AndroidBackend, id: EltId, node_index: usize, expand: bool) {
    let changed = {
        guard_some!(state = backend.trees.get_mut(&id));
        guard_some!(node = state.nodes.get(node_index));
        guard_if!(node.children.is_empty());
        let collapsed = state.collapsed_keys.contains(&node.path_key);
        guard_if!(expand && !collapsed);
        guard_if!(!expand && collapsed);
        if expand {
            state.collapsed_keys.remove(&node.path_key);
        } else {
            state.collapsed_keys.insert(node.path_key.clone());
        }
        rebuild_visible_nodes(state);
        true
    };
    when!(changed, relayout(backend, id););
}

grid_core::grid_scroll_handlers!(trees, redraw);
grid_core::grid_flush_pending_tap!(trees, emit_tree_single_tap);
fn click_accessibility_row(backend: &mut AndroidBackend, id: EltId, virtual_id: i32, action: i32) {
    guard_if!(virtual_id < 0);
    let node = backend.trees.get(&id).and_then(|state| {
        let index = *state.visible_nodes.get(virtual_id as usize)?;
        state.nodes.get(index).map(|node| (index, node.top.max(0) as usize))
    });
    guard_some!((node_index, top) = node);
    match action {
        grid::A11Y_ACTION_CLICK => {
            apply_selection_for_node(backend, id, node_index);
            backend.fire_event(id, Event::RowClicked(top));
        }
        grid::A11Y_ACTION_EXPAND => toggle_node_collapse(backend, id, node_index, true),
        grid::A11Y_ACTION_COLLAPSE => toggle_node_collapse(backend, id, node_index, false), _ => {}
    }
}
grid_core::grid_a11y_action!(trees, click_accessibility_row);
grid_core::grid_touch_handler!(trees, emit_tree_single_tap, touch_row_tap, touch_context_row);

fn touch_row_tap(backend: &mut AndroidBackend, id: EltId, row: i32, doc_x: i32, down_x: f32, down_y: f32) {
    handle_tree_row_tap(backend, id, row, doc_x, down_x, down_y);
}

fn touch_context_row(backend: &AndroidBackend, id: EltId, density: f32, doc_x: i32, doc_y: i32, header_touch: bool,
) -> Option<usize> {
    let state = backend.trees.get(&id)?;
    guard_if!(header_touch, None);
    let row = hit_row_at(state, density, doc_x, doc_y);
    guard_if!(row < 0 || (row as usize) >= state.visible_nodes.len(), None);
    let node_index = state.visible_nodes[row as usize];
    state.nodes.get(node_index).map(|node| node.top.max(0) as usize)
}
