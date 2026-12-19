//! `<Table>` as a double-buffered owner-painted grid.
//!
//! Rows arrive as plain cell strings; the `\x01…\x02` markup prefix carries the
//! per-cell colour, weight, alignment, progress and row height. Native widgets
//! in cells (`SetCell`) are reparented into this window and moved with the rows.

use super::super::{support, Win32Backend};
use super::grid::{self, CellMarkup, ColumnSpec};
use super::*;
use crate::tree::{EltId, Event, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::ShowScrollBar;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct TableState {
    columns: Vec<ColumnSpec>,
    rows: Vec<Vec<CellMarkup>>,
    selected: Vec<usize>,
    scroll: i32,
    row_height: i32,
    header: bool,
    show_grid: bool,
    word_wrap: bool,
    no_selection: bool,
    scrollbar: bool,
    cells: HashMap<(usize, usize), EltId>,
}

impl Default for TableState {
    fn default() -> Self {
        Self {
            columns: Vec::new(),
            rows: Vec::new(),
            selected: Vec::new(),
            scroll: 0,
            row_height: 0,
            header: true,
            show_grid: true,
            word_wrap: true,
            no_selection: false,
            scrollbar: true,
            cells: HashMap::new(),
        }
    }
}

thread_local! {
    static TABLES: RefCell<HashMap<EltId, TableState>> = RefCell::new(HashMap::new());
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
        .insert(hwnd.0 as usize, super::super::Role::Table);
    TABLES.with(|t| t.borrow_mut().insert(id, TableState::default()));
    hwnd
}

fn record_rect(state: &TableState, hwnd: HWND, width: i32, scale: f32, index: usize) -> RECT {
    let mut y = if state.header {
        grid::header_height(hwnd, scale)
    } else {
        0
    };
    for row in state.rows.iter().take(index) {
        let h = row
            .iter()
            .filter_map(|c| c.row_height)
            .max()
            .unwrap_or(state.row_height);
        y += grid::row_height(h, scale);
    }
    let h = state
        .rows
        .get(index)
        .map(|row| {
            row.iter()
                .filter_map(|c| c.row_height)
                .max()
                .unwrap_or(state.row_height)
        })
        .unwrap_or(state.row_height);
    RECT {
        left: 0,
        top: y,
        right: width,
        bottom: y + grid::row_height(h, scale),
    }
}

fn total_height(state: &TableState, _hwnd: HWND, scale: f32) -> i32 {
    state
        .rows
        .iter()
        .map(|row| {
            let h = row
                .iter()
                .filter_map(|c| c.row_height)
                .max()
                .unwrap_or(state.row_height);
            grid::row_height(h, scale)
        })
        .sum()
}

fn client(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    r
}

fn scroll_updated(backend: &Win32Backend, id: EltId, hwnd: HWND, delta: i32) {
    let scale = support::scale_of(hwnd);
    let r = client(hwnd);
    let header = TABLES.with(|t| {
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
    let page = (r.bottom - r.top - header).max(0);
    let total = TABLES.with(|t| {
        t.borrow()
            .get(&id)
            .map(|s| total_height(s, hwnd, scale))
            .unwrap_or(0)
    });
    let pos = TABLES.with(|t| t.borrow().get(&id).map(|s| s.scroll).unwrap_or(0));
    let newpos = grid::set_scroll(hwnd, total, page, pos + delta);
    let visible = TABLES.with(|t| t.borrow().get(&id).map(|s| s.scrollbar).unwrap_or(true));
    // `set_scroll` may show the bar again for its new range, so the declared
    // visibility is restated after every scrollbar update.
    unsafe {
        let _ = ShowScrollBar(hwnd, SB_VERT, visible);
    }
    TABLES.with(|t| {
        if let Some(s) = t.borrow_mut().get_mut(&id) {
            s.scroll = newpos;
        }
    });
    layout_cells(backend, id, hwnd);
}

fn layout_cells(backend: &Win32Backend, id: EltId, hwnd: HWND) {
    let scale = support::scale_of(hwnd);
    let r = client(hwnd);
    let width = (r.right - r.left).max(0);
    let height = (r.bottom - r.top).max(0);
    let header = TABLES.with(|t| {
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
    let data = TABLES.with(|t| {
        let t = t.borrow();
        let Some(state) = t.get(&id) else {
            return Vec::new();
        };
        let widths = grid::column_widths(&state.columns, width);
        state
            .cells
            .iter()
            .map(|(&(row, col), &child)| (row, col, child, widths.clone()))
            .collect::<Vec<_>>()
    });
    for (row, col, child, widths) in data {
        let Some(&child_hwnd) = backend.widgets.get(&child) else {
            continue;
        };
        let state = TABLES.with(|t| {
            let t = t.borrow();
            t.get(&id).map(|s| {
                let rr = record_rect(s, hwnd, width, scale, row);
                let left: i32 = widths.iter().take(col).sum();
                let cw = widths.get(col).copied().unwrap_or(0);
                let y = rr.top - s.scroll;
                (y, left, cw, rr.bottom - rr.top)
            })
        });
        let Some((y, left, cw, rh)) = state else {
            continue;
        };
        // Label-backed cells stand in for painted item text, so inset them
        // horizontally by the same 4px the grid path uses in draw_text_cell.
        // Other cell widgets keep the whole cell, like Qt's setCellWidget.
        let pad = match backend.kinds.get(&child) {
            Some(WidgetKind::Text | WidgetKind::Image | WidgetKind::Hyperlink) => {
                support::logical_to_physical(4, scale)
            }
            _ => 0,
        };
        let left = left + pad;
        let cw = (cw - 2 * pad).max(1);
        let visible = y + rh > header && y < height;
        if visible {
            unsafe {
                let _ = SetWindowPos(
                    child_hwnd,
                    None,
                    left,
                    y,
                    cw,
                    rh.max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let _ = ShowWindow(child_hwnd, SW_SHOWNA);
            }
        } else {
            unsafe {
                let _ = ShowWindow(child_hwnd, SW_HIDE);
            }
        }
    }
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
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.columns = columns;
                }
            });
            layout_cells(backend, id, hwnd);
            invalidate(hwnd);
            scroll_updated(backend, id, hwnd, 0);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            let parsed: Vec<Vec<CellMarkup>> = rows
                .iter()
                .map(|row| row.iter().map(|c| grid::parse_cell_markup(c)).collect())
                .collect();
            let total_width = (client(hwnd).right - client(hwnd).left).max(0);
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.rows = parsed;
                    s.selected.retain(|i| *i < s.rows.len());
                    let _ = total_width;
                }
            });
            scroll_updated(backend, id, hwnd, 0);
            layout_cells(backend, id, hwnd);
            invalidate(hwnd);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.selected = rows.clone();
                }
            });
            invalidate(hwnd);
            true
        }
        (PropKind::Header, PropValue::Bool(b)) => {
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.header = *b;
                }
            });
            scroll_updated(backend, id, hwnd, 0);
            layout_cells(backend, id, hwnd);
            invalidate(hwnd);
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(b)) => {
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.show_grid = *b;
                }
            });
            invalidate(hwnd);
            true
        }
        (PropKind::WordWrap, PropValue::Bool(b)) => {
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.word_wrap = *b;
                }
            });
            invalidate(hwnd);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(b)) => {
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.no_selection = *b;
                }
            });
            invalidate(hwnd);
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.scrollbar = *show;
                }
            });
            unsafe {
                let _ = ShowScrollBar(hwnd, SB_VERT, *show);
            }
            // Hiding the bar widens the client area the columns divide.
            scroll_updated(backend, id, hwnd, 0);
            layout_cells(backend, id, hwnd);
            invalidate(hwnd);
            true
        }
        (PropKind::RowHeight, PropValue::Int(h)) => {
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.row_height = *h as i32;
                }
            });
            scroll_updated(backend, id, hwnd, 0);
            layout_cells(backend, id, hwnd);
            invalidate(hwnd);
            true
        }
        (PropKind::SortCol, _) | (PropKind::SortAsc, _) => true,
        _ => false,
    }
}

pub(crate) fn query(backend: &Win32Backend, id: EltId, what: QueryKind) -> Option<(i32, i32)> {
    let scale = backend.scale();
    let (w, h) = if what == QueryKind::MinSizeHint {
        (80, 60)
    } else {
        let fixed = TABLES.with(|t| {
            t.borrow()
                .get(&id)
                .map(|s| {
                    let widths: i32 = s.columns.iter().map(|c| c.width.max(0)).sum();
                    let flex = s.columns.iter().filter(|c| c.width <= 0).count() as i32 * 120;
                    widths + flex
                })
                .unwrap_or(0)
        });
        (fixed.max(240), 150)
    };
    Some((
        support::physical_to_logical(w, scale),
        support::physical_to_logical(h, scale),
    ))
}

pub(crate) fn on_size(backend: &mut Win32Backend, id: EltId, hwnd: HWND) {
    scroll_updated(backend, id, hwnd, 0);
    layout_cells(backend, id, hwnd);
    invalidate(hwnd);
}

pub(crate) fn forget(_backend: &mut Win32Backend, id: EltId) {
    let removed = TABLES.with(|t| t.borrow_mut().remove(&id));
    if removed.is_some() {
        return;
    }
    // The node being destroyed is a cell child, not a table: drop its mapping so
    // a rebuilt row does not keep pointing at a dead native window.
    TABLES.with(|t| {
        for state in t.borrow_mut().values_mut() {
            state.cells.retain(|_, child| *child != id);
        }
    });
}

pub(crate) fn set_cell(
    backend: &mut Win32Backend,
    table: EltId,
    child: EltId,
    row: usize,
    column: usize,
) {
    let old = TABLES.with(|t| {
        t.borrow_mut()
            .get_mut(&table)
            .map(|s| s.cells.insert((row, column), child))
            .flatten()
    });
    if let Some(old) = old {
        if old != child {
            if let Some(&hwnd) = backend.widgets.get(&old) {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }
    let (Some(&table_hwnd), Some(&child_hwnd)) =
        (backend.widgets.get(&table), backend.widgets.get(&child))
    else {
        return;
    };
    unsafe {
        let _ = SetParent(child_hwnd, Some(table_hwnd));
    }
    layout_cells(backend, table, table_hwnd);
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
        let data = TABLES.with(|t| {
            let t = t.borrow();
            t.get(&id).map(|s| {
                (
                    s.columns.clone(),
                    s.rows.clone(),
                    s.selected.clone(),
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
            rows,
            selected,
            scroll,
            header,
            show_grid,
            no_selection,
            row_height,
        )) = data
        {
            let header_h = if header {
                grid::header_height(hwnd, scale)
            } else {
                0
            };
            let widths = grid::column_widths(&columns, width);
            let mut y = header_h - scroll;
            for (index, row) in rows.iter().enumerate() {
                let rh = grid::row_height(
                    row.iter()
                        .filter_map(|c| c.row_height)
                        .max()
                        .unwrap_or(row_height),
                    scale,
                );
                if y + rh <= header_h {
                    y += rh;
                    continue;
                }
                if y >= height {
                    break;
                }
                let is_selected = !no_selection && selected.contains(&index);
                if is_selected {
                    let bar = RECT {
                        left: 0,
                        top: y,
                        right: width,
                        bottom: y + rh,
                    };
                    FillRect(mem, &bar, GetSysColorBrush(COLOR_HIGHLIGHT));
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
                    let markup = row.get(col).cloned().unwrap_or_default();
                    let bg = markup.bg.unwrap_or(if is_selected {
                        crate::types::Color::Inherit
                    } else {
                        crate::types::Color::White
                    });
                    if bg != crate::types::Color::Inherit {
                        grid::fill(mem, cell, bg);
                    }
                    let mut content = cell;
                    if let Some(ref icon) = markup.icon {
                        grid::draw_icon(mem, icon, cell, scale);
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
                    let cell = RECT {
                        left: x,
                        top: 0,
                        right: x + cw,
                        bottom: header_h,
                    };
                    grid::draw_text_cell(
                        hwnd,
                        mem,
                        cell,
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

fn row_at(backend: &Win32Backend, id: EltId, hwnd: HWND, y: i32) -> Option<(usize, i32)> {
    let scale = support::scale_of(hwnd);
    TABLES.with(|t| {
        let t = t.borrow();
        let s = t.get(&id)?;
        let header = if s.header {
            grid::header_height(hwnd, scale)
        } else {
            0
        };
        if y < header {
            return None;
        }
        let mut top = header - s.scroll;
        for (i, row) in s.rows.iter().enumerate() {
            let rh = grid::row_height(
                row.iter()
                    .filter_map(|c| c.row_height)
                    .max()
                    .unwrap_or(s.row_height),
                scale,
            );
            if y >= top && y < top + rh {
                let _ = backend;
                return Some((i, top));
            }
            top += rh;
        }
        None
    })
}

fn column_at(id: EltId, hwnd: HWND, x: i32) -> Option<usize> {
    let width = (client(hwnd).right - client(hwnd).left).max(0);
    TABLES.with(|t| {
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

fn select_row(backend: &mut Win32Backend, id: EltId, hwnd: HWND, row: usize) {
    let no_selection =
        TABLES.with(|t| t.borrow().get(&id).map(|s| s.no_selection).unwrap_or(false));
    if !no_selection {
        TABLES.with(|t| {
            if let Some(s) = t.borrow_mut().get_mut(&id) {
                s.selected = vec![row];
            }
        });
        backend.fire_event(id, Event::SelectionChanged(vec![row]));
    }
    invalidate(hwnd);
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
            let delta = match super::super::support::loword(wparam.0) as u32 {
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
            scroll_updated(backend, id, hwnd, delta);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = super::super::support::hiword(wparam.0) as i16 as i32;
            scroll_updated(backend, id, hwnd, -delta / 120 * 60);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONUP => {
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            let scale = support::scale_of(hwnd);
            let header = TABLES.with(|t| {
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
            let hit_row = row_at(backend, id, hwnd, y).map(|(row, _)| row);
            let logical_x = support::physical_to_logical(x, scale);
            let logical_y = support::physical_to_logical(y, scale);
            if msg == WM_RBUTTONUP {
                // Selection changes immediately; the runner invokes the
                // existing row-right-click callback and opens the context menu
                // from this single unified event with the same row/context.
                if let Some(row) = hit_row {
                    select_row(backend, id, hwnd, row);
                }
                backend.fire_event(
                    id,
                    Event::ContextMenuRequest {
                        row: hit_row,
                        x: Some(logical_x),
                        y: Some(logical_y),
                    },
                );
            } else if let Some(row) = hit_row {
                select_row(backend, id, hwnd, row);
                let event = if msg == WM_LBUTTONDBLCLK {
                    Event::RowDoubleClicked(row)
                } else {
                    Event::RowClicked(row)
                };
                backend.fire_event(id, event);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let current = TABLES.with(|t| {
                t.borrow()
                    .get(&id)
                    .and_then(|s| s.selected.first().copied())
                    .unwrap_or(0)
            });
            let count = TABLES.with(|t| t.borrow().get(&id).map(|s| s.rows.len()).unwrap_or(0));
            if count == 0 {
                return LRESULT(0);
            }
            let next = if vk == VK_UP.0 {
                current.saturating_sub(1)
            } else if vk == VK_DOWN.0 {
                (current + 1).min(count - 1)
            } else if vk == VK_HOME.0 {
                0
            } else if vk == VK_END.0 {
                count - 1
            } else {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            };
            TABLES.with(|t| {
                if let Some(s) = t.borrow_mut().get_mut(&id) {
                    s.selected = vec![next];
                }
            });
            invalidate(hwnd);
            backend.fire_event(id, Event::SelectionChanged(vec![next]));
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
