//! `<Tree>` as a double-buffered owner-painted grid with an outline column.
//!
//! Rows arrive as `[depth, cells…]`. The header and columns are the same shape
//! as `<Table>`; the first column additionally carries the expansion triangle
//! and indentation. Selections and row callbacks use top-level row indexes, as
//! the Qt5 and AppKit ports do.

use super::super::{support, Win32Backend};
use super::grid::{self, CellMarkup, ColumnSpec};
use super::*;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct TreeNode {
    cells: Vec<CellMarkup>,
    depth: usize,
    children: Vec<usize>,
    top: usize,
    expanded: bool,
}

struct TreeState {
    columns: Vec<ColumnSpec>,
    nodes: Vec<TreeNode>,
    roots: Vec<usize>,
    selected: Vec<usize>,
    selected_nodes: Vec<usize>,
    scroll: i32,
    row_height: i32,
    header: bool,
    show_grid: bool,
    no_selection: bool,
}

impl Default for TreeState {
    fn default() -> Self {
        Self {
            columns: Vec::new(),
            nodes: Vec::new(),
            roots: Vec::new(),
            selected: Vec::new(),
            selected_nodes: Vec::new(),
            scroll: 0,
            row_height: 0,
            header: true,
            show_grid: true,
            no_selection: false,
        }
    }
}

thread_local! {
    static TREES: RefCell<HashMap<EltId, TreeState>> = RefCell::new(HashMap::new());
}

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND) -> HWND {
    let hwnd = own_child(
        backend,
        parent,
        WS_VISIBLE | WS_CLIPCHILDREN | WS_VSCROLL,
        WINDOW_EX_STYLE(0),
    );
    backend
        .roles
        .insert(hwnd.0 as usize, super::super::Role::Tree);
    TREES.with(|t| t.borrow_mut().insert(id, TreeState::default()));
    hwnd
}

fn client(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    r
}

fn build_nodes(rows: &[Vec<String>]) -> (Vec<TreeNode>, Vec<usize>) {
    let mut nodes: Vec<TreeNode> = Vec::new();
    let mut roots = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for raw in rows {
        let depth = raw
            .first()
            .and_then(|d| d.trim().parse::<usize>().ok())
            .unwrap_or(0)
            .min(stack.len());
        let cells: Vec<CellMarkup> = raw
            .iter()
            .skip(1)
            .map(|c| grid::parse_cell_markup(c))
            .collect();
        let index = nodes.len();
        let top = if depth == 0 {
            roots.push(index);
            index
        } else {
            let parent = stack[depth - 1];
            nodes[parent].children.push(index);
            nodes[parent].top
        };
        nodes.push(TreeNode {
            cells,
            depth,
            children: Vec::new(),
            top,
            expanded: true,
        });
        stack.truncate(depth);
        stack.push(index);
    }
    (nodes, roots)
}

fn visible_nodes(state: &TreeState) -> Vec<usize> {
    let mut out = Vec::new();
    fn walk(state: &TreeState, index: usize, out: &mut Vec<usize>) {
        out.push(index);
        if state.nodes[index].expanded {
            for &child in &state.nodes[index].children {
                walk(state, child, out);
            }
        }
    }
    for &root in &state.roots {
        walk(state, root, &mut out);
    }
    out
}

fn node_height(state: &TreeState, index: usize, scale: f32) -> i32 {
    let h = state.nodes[index]
        .cells
        .iter()
        .filter_map(|c| c.row_height)
        .max()
        .unwrap_or(state.row_height);
    grid::row_height(h, scale)
}

fn total_height(state: &TreeState, visible: &[usize], scale: f32) -> i32 {
    visible.iter().map(|&i| node_height(state, i, scale)).sum()
}

fn update_scroll(backend: &Win32Backend, id: EltId, hwnd: HWND, delta: i32) {
    let scale = support::scale_of(hwnd);
    let r = client(hwnd);
    let visible = TREES.with(|t| {
        t.borrow()
            .get(&id)
            .map(|s| {
                let header = if s.header {
                    grid::header_height(hwnd, scale)
                } else {
                    0
                };
                let page = (r.bottom - r.top - header).max(0);
                let vis = visible_nodes(s);
                let total = total_height(s, &vis, scale);
                (page, total)
            })
            .unwrap_or((0, 0))
    });
    let (page, total) = visible;
    let pos = TREES.with(|t| t.borrow().get(&id).map(|s| s.scroll).unwrap_or(0));
    let newpos = grid::set_scroll(hwnd, total, page, pos + delta);
    TREES.with(|t| {
        if let Some(s) = t.borrow_mut().get_mut(&id) {
            s.scroll = newpos;
        }
    });
    invalidate(hwnd);
    let _ = backend;
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Tabs, PropValue::Rows(cols)) => {
            let columns = grid::parse_columns(cols);
            TREES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.columns = columns;
                }
            });
            update_scroll(backend, id, hwnd, 0);
            invalidate(hwnd);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let (nodes, roots) = build_nodes(rows);
            TREES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.nodes = nodes;
                    s.roots = roots;
                    s.selected.clear();
                    s.selected_nodes.clear();
                }
            });
            update_scroll(backend, id, hwnd, 0);
            invalidate(hwnd);
            true
        }
        (PropKind::Selection, PropValue::Selection(tops)) => {
            let vis = TREES.with(|t| t.borrow().get(&id).map(visible_nodes).unwrap_or_default());
            TREES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.selected = tops.clone();
                    let nodes = s
                        .nodes
                        .iter()
                        .map(|n| tops.contains(&n.top))
                        .collect::<Vec<_>>();
                    s.selected_nodes = vis.into_iter().filter(|&i| nodes[i]).collect();
                }
            });
            invalidate(hwnd);
            true
        }
        (PropKind::Header, PropValue::Bool(b)) => {
            TREES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.header = *b;
                }
            });
            update_scroll(backend, id, hwnd, 0);
            invalidate(hwnd);
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(b)) => {
            TREES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.show_grid = *b;
                }
            });
            invalidate(hwnd);
            true
        }
        (PropKind::RowHeight, PropValue::Int(h)) => {
            TREES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.row_height = *h as i32;
                }
            });
            update_scroll(backend, id, hwnd, 0);
            invalidate(hwnd);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(b)) => {
            TREES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.no_selection = *b;
                }
            });
            invalidate(hwnd);
            true
        }
        (PropKind::SortCol, _) | (PropKind::SortAsc, _) => true,
        _ => false,
    }
}

pub(crate) fn query(backend: &Win32Backend, _id: EltId, what: QueryKind) -> Option<(i32, i32)> {
    let scale = backend.scale();
    let (w, h) = if what == QueryKind::MinSizeHint {
        (80, 60)
    } else {
        (240, 150)
    };
    Some((
        support::physical_to_logical(w, scale),
        support::physical_to_logical(h, scale),
    ))
}

pub(crate) fn on_size(backend: &mut Win32Backend, id: EltId, hwnd: HWND) {
    update_scroll(backend, id, hwnd, 0);
    invalidate(hwnd);
}

pub(crate) fn forget(_backend: &mut Win32Backend, id: EltId) {
    TREES.with(|t| {
        t.borrow_mut().remove(&id);
    });
}

fn draw_triangle(hdc: HDC, x: i32, y: i32, size: i32, expanded: bool) {
    let brush = unsafe { CreateSolidBrush(COLORREF(GetSysColor(COLOR_WINDOWTEXT))) };
    let old = unsafe { SelectObject(hdc, HGDIOBJ(brush.0)) };
    let old_pen = unsafe { SelectObject(hdc, GetStockObject(NULL_PEN)) };
    let points = if expanded {
        [
            POINT { x, y },
            POINT { x: x + size, y },
            POINT {
                x: x + size / 2,
                y: y + size,
            },
        ]
    } else {
        [
            POINT { x, y },
            POINT { x, y: y + size },
            POINT {
                x: x + size,
                y: y + size / 2,
            },
        ]
    };
    unsafe {
        let _ = Polygon(hdc, &points);
        SelectObject(hdc, old);
        SelectObject(hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

pub(crate) fn paint(backend: &Win32Backend, hwnd: HWND) -> LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return LRESULT(0);
    };
    let scale = support::scale_of(hwnd);
    unsafe {
        let (hdc, ps, mem, bmp, old) = backend.begin_paint(hwnd);
        let r = client(hwnd);
        let width = (r.right - r.left).max(0);
        let height = (r.bottom - r.top).max(0);
        FillRect(mem, &r, GetSysColorBrush(COLOR_WINDOW));
        let data = TREES.with(|t| {
            let t = t.borrow();
            t.get(&id).map(|s| {
                let vis = visible_nodes(s);
                (
                    s.columns.clone(),
                    s.nodes
                        .iter()
                        .map(|n| {
                            (
                                n.depth,
                                n.cells.clone(),
                                n.children.len(),
                                n.expanded,
                                n.top,
                            )
                        })
                        .collect::<Vec<_>>(),
                    vis,
                    s.selected_nodes.clone(),
                    s.scroll,
                    s.header,
                    s.show_grid,
                    s.no_selection,
                    s.row_height,
                )
            })
        });
        if let Some((
            columns,
            nodes,
            visible,
            selected,
            scroll,
            header,
            show_grid,
            no_selection,
            row_h,
        )) = data
        {
            let header_h = if header {
                grid::header_height(hwnd, scale)
            } else {
                0
            };
            let widths = grid::column_widths(&columns, width);
            let mut y = header_h - scroll;
            for &index in &visible {
                let (depth, cells, child_count, expanded, _top) = &nodes[index];
                let h = cells
                    .iter()
                    .filter_map(|c| c.row_height)
                    .max()
                    .unwrap_or(row_h);
                let rh = grid::row_height(h, scale);
                if y + rh <= header_h {
                    y += rh;
                    continue;
                }
                if y >= height {
                    break;
                }
                let is_selected = !no_selection && selected.contains(&index);
                if is_selected {
                    FillRect(
                        mem,
                        &RECT {
                            left: 0,
                            top: y,
                            right: width,
                            bottom: y + rh,
                        },
                        GetSysColorBrush(COLOR_HIGHLIGHT),
                    );
                }
                let mut x = 0;
                for (col, spec) in columns.iter().enumerate() {
                    let cw = widths.get(col).copied().unwrap_or(0);
                    let cell = RECT {
                        left: x,
                        top: y,
                        right: x + cw,
                        bottom: y + rh,
                    };
                    let markup = cells.get(col).cloned().unwrap_or_default();
                    let bg = markup.bg.unwrap_or(if is_selected {
                        crate::types::Color::Inherit
                    } else {
                        crate::types::Color::White
                    });
                    if bg != crate::types::Color::Inherit {
                        grid::fill(mem, cell, bg);
                    }
                    let mut content = cell;
                    if col == 0 {
                        let indent = support::logical_to_physical(*depth as i32 * 16, scale);
                        content.left += indent;
                        if *child_count > 0 {
                            let tri = support::logical_to_physical(8, scale).max(6);
                            let tx = content.left + support::logical_to_physical(3, scale);
                            let ty = y + (rh - tri) / 2;
                            draw_triangle(mem, tx, ty, tri, *expanded);
                        }
                        content.left += support::logical_to_physical(16, scale);
                    }
                    if let Some(ref icon) = markup.icon {
                        grid::draw_icon(mem, icon, content, scale);
                        content.left += support::logical_to_physical(22, scale);
                    }
                    if let Some(pct) = markup.progress {
                        grid::draw_progress(mem, cell, pct, scale);
                    } else {
                        grid::draw_text_cell(
                            hwnd,
                            mem,
                            content,
                            &markup.text,
                            markup.align.as_deref().unwrap_or(&spec.align),
                            markup.fg.unwrap_or(crate::types::Color::Inherit),
                            markup.bold,
                            markup.disabled,
                            is_selected,
                        );
                    }
                    x += cw;
                }
                if show_grid {
                    let line = CreateSolidBrush(COLORREF(GetSysColor(COLOR_3DLIGHT)));
                    let mut px = 0;
                    for w in &widths {
                        px += *w;
                        let _ = FillRect(
                            mem,
                            &RECT {
                                left: px - 1,
                                top: y,
                                right: px,
                                bottom: y + rh,
                            },
                            line,
                        );
                    }
                    let _ = FillRect(
                        mem,
                        &RECT {
                            left: 0,
                            top: y + rh - 1,
                            right: width,
                            bottom: y + rh,
                        },
                        line,
                    );
                    let _ = DeleteObject(HGDIOBJ(line.0));
                }
                y += rh;
            }
            if header {
                let hr = RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: header_h,
                };
                FillRect(mem, &hr, GetSysColorBrush(COLOR_3DFACE));
                let mut x = 0;
                for (col, spec) in columns.iter().enumerate() {
                    let cw = widths.get(col).copied().unwrap_or(0);
                    grid::draw_text_cell(
                        hwnd,
                        mem,
                        RECT {
                            left: x,
                            top: 0,
                            right: x + cw,
                            bottom: header_h,
                        },
                        &spec.name,
                        if spec.align.is_empty() {
                            "left"
                        } else {
                            &spec.align
                        },
                        crate::types::Color::Inherit,
                        true,
                        false,
                        false,
                    );
                    x += cw;
                }
                let line = CreateSolidBrush(COLORREF(GetSysColor(COLOR_3DSHADOW)));
                let _ = FillRect(
                    mem,
                    &RECT {
                        left: 0,
                        top: header_h - 1,
                        right: width,
                        bottom: header_h,
                    },
                    line,
                );
                let _ = DeleteObject(HGDIOBJ(line.0));
            }
            backend.end_paint(hwnd, hdc, &ps, mem, bmp, old);
            return LRESULT(0);
        }
        backend.end_paint(hwnd, hdc, &ps, mem, bmp, old);
    }
    LRESULT(0)
}

fn visible_row_at(id: EltId, hwnd: HWND, y: i32) -> Option<(usize, usize, i32, i32)> {
    let scale = support::scale_of(hwnd);
    TREES.with(|t| {
        let t = t.borrow();
        let s = t.get(&id)?;
        let vis = visible_nodes(s);
        let header = if s.header {
            grid::header_height(hwnd, scale)
        } else {
            0
        };
        if y < header {
            return None;
        }
        let mut top = header - s.scroll;
        for (pos, &index) in vis.iter().enumerate() {
            let rh = node_height(s, index, scale);
            if y >= top && y < top + rh {
                return Some((pos, index, top, rh));
            }
            top += rh;
        }
        None
    })
}

fn column_at(id: EltId, hwnd: HWND, x: i32) -> Option<usize> {
    let width = (client(hwnd).right - client(hwnd).left).max(0);
    TREES.with(|t| {
        let t = t.borrow();
        let s = t.get(&id)?;
        let widths = grid::column_widths(&s.columns, width);
        let mut left = 0;
        for (i, w) in widths.iter().enumerate() {
            if x >= left && x < left + w {
                return Some(i);
            }
            left += w;
        }
        None
    })
}

fn select_node(backend: &mut Win32Backend, id: EltId, hwnd: HWND, node: usize) -> Option<usize> {
    let top = TREES.with(|t| {
        t.borrow()
            .get(&id)
            .and_then(|s| s.nodes.get(node).map(|n| n.top))
    })?;
    let no_selection = TREES.with(|t| t.borrow().get(&id).map(|s| s.no_selection).unwrap_or(false));
    if !no_selection {
        TREES.with(|t| {
            if let Some(s) = t.borrow_mut().get_mut(&id) {
                s.selected = vec![top];
                s.selected_nodes = vec![node];
            }
        });
        backend.fire_event(id, Event::SelectionChanged(vec![top]));
    }
    invalidate(hwnd);
    Some(top)
}

pub(crate) fn on_message(
    backend: &mut Win32Backend,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        WM_VSCROLL => {
            let mut si = SCROLLINFO {
                cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                fMask: SIF_ALL,
                ..Default::default()
            };
            unsafe {
                let _ = GetScrollInfo(hwnd, SB_VERT, &mut si);
            }
            let page = si.nPage as i32;
            let delta = match support::loword(wparam.0) as u32 {
                x if x == SB_LINEUP.0 as u32 => -20,
                x if x == SB_LINEDOWN.0 as u32 => 20,
                x if x == SB_PAGEUP.0 as u32 => -page,
                x if x == SB_PAGEDOWN.0 as u32 => page,
                x if x == SB_THUMBTRACK.0 as u32 || x == SB_THUMBPOSITION.0 as u32 => {
                    si.nTrackPos - si.nPos
                }
                x if x == SB_TOP.0 as u32 => -si.nPos,
                x if x == SB_BOTTOM.0 as u32 => si.nMax,
                _ => 0,
            };
            update_scroll(backend, id, hwnd, delta);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = support::hiword(wparam.0) as i16 as i32;
            update_scroll(backend, id, hwnd, -delta / 120 * 60);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONUP => {
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            let scale = support::scale_of(hwnd);
            let header = TREES.with(|t| {
                t.borrow()
                    .get(&id)
                    .map(|s| {
                        if s.header {
                            grid::header_height(hwnd, scale)
                        } else {
                            0
                        }
                    })
                    .unwrap_or(0)
            });
            if y < header && msg != WM_RBUTTONUP {
                if let Some(col) = column_at(id, hwnd, x) {
                    backend.fire_event(id, Event::HeaderClicked(col));
                }
                return LRESULT(0);
            }
            let hit = visible_row_at(id, hwnd, y);
            let logical_x = support::physical_to_logical(x, scale);
            let logical_y = support::physical_to_logical(y, scale);
            if msg == WM_RBUTTONUP {
                // Selection changes immediately; the runner invokes the
                // existing row-right-click callback and opens the context menu
                // from this single unified event with the same row/context.
                let row = hit.and_then(|(_pos, node, _top, _rh)| {
                    select_node(backend, id, hwnd, node)
                });
                backend.fire_event(
                    id,
                    Event::ContextMenuRequest {
                        row,
                        x: Some(logical_x),
                        y: Some(logical_y),
                    },
                );
            } else if let Some((_pos, node, _top, _rh)) = hit {
                let depth = TREES.with(|t| {
                    t.borrow()
                        .get(&id)
                        .and_then(|s| s.nodes.get(node).map(|n| n.depth))
                        .unwrap_or(0)
                });
                let indent = support::logical_to_physical(depth as i32 * 16, scale);
                if x < indent + support::logical_to_physical(20, scale) {
                    let has_children = TREES.with(|t| {
                        t.borrow()
                            .get(&id)
                            .and_then(|s| s.nodes.get(node).map(|n| !n.children.is_empty()))
                            .unwrap_or(false)
                    });
                    if has_children {
                        TREES.with(|t| {
                            if let Some(s) = t.borrow_mut().get_mut(&id) {
                                if let Some(n) = s.nodes.get_mut(node) {
                                    n.expanded = !n.expanded;
                                }
                            }
                        });
                        update_scroll(backend, id, hwnd, 0);
                        return LRESULT(0);
                    }
                }
                if let Some(top) = select_node(backend, id, hwnd, node) {
                    let event = if msg == WM_LBUTTONDBLCLK {
                        Event::RowDoubleClicked(top)
                    } else {
                        Event::RowClicked(top)
                    };
                    backend.fire_event(id, event);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let vis = TREES.with(|t| {
                t.borrow()
                    .get(&id)
                    .map(|s| visible_nodes(s))
                    .unwrap_or_default()
            });
            if vis.is_empty() {
                return LRESULT(0);
            }
            let selected = TREES.with(|t| {
                t.borrow()
                    .get(&id)
                    .and_then(|s| s.selected.first().copied())
                    .unwrap_or(0)
            });
            let current_pos = vis
                .iter()
                .position(|&i| {
                    TREES.with(|t| {
                        t.borrow()
                            .get(&id)
                            .and_then(|s| s.nodes.get(i).map(|n| n.top == selected))
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(0);
            let next_pos = if vk == VK_UP.0 {
                current_pos.saturating_sub(1)
            } else if vk == VK_DOWN.0 {
                (current_pos + 1).min(vis.len() - 1)
            } else if vk == VK_HOME.0 {
                0
            } else if vk == VK_END.0 {
                vis.len() - 1
            } else {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            };
            if let Some(top) = select_node(backend, id, hwnd, vis[next_pos]) {
                backend.fire_event(id, Event::RowClicked(top));
            }
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            invalidate(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub(crate) fn on_notify(_backend: &mut Win32Backend, _id: EltId, _hwnd: HWND, _code: u32) {}
