//! `<ScrollBar>` drawn from a Rust-generated display list and driven by the
//! generic `NativeCanvasView` pointer forwarding.

use super::super::bridge::HostRuntime;
use super::super::{support, AndroidBackend};
use super::self_drawn::encode_commands;
use crate::canvas::Canvas;
use crate::input::InputEvent;
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue, QueryKind};

#[derive(Clone, Debug)]
pub(in crate::ports::android) struct State {
    min: i64,
    max: i64,
    page: i64,
    value: i64,
    horizontal: bool,
    width: i32,
    height: i32,
    enabled: bool,
    thumb_color: Option<Color>,
    bg_color: Option<Color>,
    grabbing: bool,
    grab_offset: f64,
    down_x: f64,
    down_y: f64,
    moved: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            min: 0,
            max: 100,
            page: 10,
            value: 0,
            horizontal: false,
            width: 0,
            height: 0,
            enabled: true,
            thumb_color: None,
            bg_color: None,
            grabbing: false,
            grab_offset: 0.0,
            down_x: 0.0,
            down_y: 0.0,
            moved: false,
        }
    }
}

fn clamp(value: i64, low: i64, high: i64) -> i64 {
    value.max(low).min(high)
}

fn span(state: &State) -> f64 {
    ((state.max as i128 - state.min as i128) as f64).max(0.0)
}

fn position(state: &State) -> f64 {
    let span = span(state);
    if span <= 0.0 {
        return 0.0;
    }
    ((state.value as i128 - state.min as i128) as f64 / span).clamp(0.0, 1.0)
}

fn knob_proportion(state: &State) -> f64 {
    let span = span(state);
    let page = (state.page.max(0)) as f64;
    if span <= 0.0 {
        return 1.0;
    }
    let total = span + page;
    if !total.is_finite() || total <= 0.0 {
        return 1.0;
    }
    (page / total).clamp(0.0, 1.0)
}

fn value_at(state: &State, pos: f64) -> i64 {
    let pos = pos.clamp(0.0, 1.0);
    if pos <= 0.0 {
        return state.min;
    }
    if pos >= 1.0 {
        return state.max;
    }
    let span = state.max as i128 - state.min as i128;
    if span >= 0 {
        let offset = pos * span as f64;
        if !offset.is_finite() || offset <= 0.0 {
            return state.min;
        }
        if offset >= span as f64 {
            return state.max;
        }
        let delta = offset.round() as i64;
        return clamp(state.min.saturating_add(delta), state.min, state.max);
    }
    let raw = state.min as f64 + pos * (state.max as f64 - state.min as f64);
    if !raw.is_finite() || raw <= state.min as f64 {
        return state.min;
    }
    if raw >= state.max as f64 {
        return state.max;
    }
    clamp(raw.round() as i64, state.min, state.max)
}

fn page_value(state: &State, forward: bool) -> i64 {
    let step = if state.page <= 0 { 1 } else { state.page };
    if forward {
        clamp(state.value.saturating_add(step), state.min, state.max)
    } else {
        clamp(state.value.saturating_sub(step), state.min, state.max)
    }
}

struct Geometry {
    track_x: f64,
    track_y: f64,
    track_w: f64,
    track_h: f64,
    thumb_x: f64,
    thumb_y: f64,
    thumb_w: f64,
    thumb_h: f64,
}

fn geometry(state: &State) -> Option<Geometry> {
    let width = state.width as f64;
    let height = state.height as f64;
    let inset_x = 2.0f64.min(width / 2.0);
    let inset_y = 2.0f64.min(height / 2.0);
    let tx = inset_x;
    let ty = inset_y;
    let tw = (width - inset_x - tx).max(0.0);
    let th = (height - inset_y - ty).max(0.0);
    let proportion = knob_proportion(state);
    let pos = position(state);
    let track_len = if state.horizontal { tw } else { th };
    let cross_len = if state.horizontal { th } else { tw };
    if track_len <= 0.0 || cross_len <= 0.0 {
        return None;
    }
    let min_len = 16.0f64.min(track_len);
    let mut thumb_len = track_len * proportion;
    thumb_len = thumb_len.clamp(min_len, track_len);
    let travel = (track_len - thumb_len).max(0.0);
    let start = (if state.horizontal { tx } else { ty }) + pos * travel;
    let (thumb_x, thumb_y, thumb_w, thumb_h) = if state.horizontal {
        (start, ty, thumb_len, cross_len)
    } else {
        (tx, start, cross_len, thumb_len)
    };
    Some(Geometry {
        track_x: tx,
        track_y: ty,
        track_w: tw,
        track_h: th,
        thumb_x,
        thumb_y,
        thumb_w,
        thumb_h,
    })
}

fn apply_geometry(host: &HostRuntime, handle: u64, rect: crate::types::Rect, density: f32) {
    let (x, y, width, height) = support::rect_to_px(rect, density);
    if let Err(err) = host.set_geometry_px(handle, x, y, width, height) {
        support::log_error(&format!("setGeometryPx(handle {handle}) failed: {err}"));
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
        .and_then(|window| backend.id_to_handle.get(window).copied())
        .unwrap_or(0);
    super::create_canvas_view(
        backend,
        handle,
        parent_handle,
        window_handle,
        "Scroll bar",
        false,
        true,
        true,
    )
}

pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId) {
    if let Some(handle) = backend.id_to_handle.get(&id).copied() {
        super::destroy_canvas_view(backend, handle);
    }
}

pub(in crate::ports::android) fn apply(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            if super::splitter::is_pane_descendant(backend, id) {
                return super::splitter::apply_child_geometry(backend, id, handle, *rect);
            }
            if super::table::is_cell_descendant(backend, id) {
                return true;
            }
            let density = backend.density();
            if let Some(host) = backend.host() {
                apply_geometry(host, handle, *rect, density);
            }
            {
                let state = backend.scroll_bar_state(id);
                state.width = rect.width.max(0);
                state.height = rect.height.max(0);
            }
            redraw(backend, id, handle);
            true
        }
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            backend.scroll_bar_state(id).horizontal = *horizontal;
            backend.set_scroll_bar_horizontal(id, *horizontal);
            redraw(backend, id, handle);
            true
        }
        (PropKind::PageStep, PropValue::Int(page)) => {
            let state = backend.scroll_bar_state(id);
            state.page = (*page).max(0);
            redraw(backend, id, handle);
            true
        }
        (PropKind::Min, value) => {
            let Some(number) = support::prop_number(value) else { return false };
            let state = backend.scroll_bar_state(id);
            state.min = number.round() as i64;
            state.max = state.max.max(state.min);
            state.value = clamp(state.value, state.min, state.max);
            redraw(backend, id, handle);
            true
        }
        (PropKind::Max, value) => {
            let Some(number) = support::prop_number(value) else { return false };
            let state = backend.scroll_bar_state(id);
            state.max = (number.round() as i64).max(state.min);
            state.value = clamp(state.value, state.min, state.max);
            redraw(backend, id, handle);
            true
        }
        (PropKind::Value, value) => {
            let Some(number) = support::prop_number(value) else { return false };
            let state = backend.scroll_bar_state(id);
            state.value = clamp(number.round() as i64, state.min, state.max);
            redraw(backend, id, handle);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            backend.scroll_bar_state(id).thumb_color =
                if matches!(color, Color::Inherit) { None } else { Some(*color) };
            redraw(backend, id, handle);
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            backend.scroll_bar_state(id).bg_color =
                if matches!(color, Color::Inherit) { None } else { Some(*color) };
            redraw(backend, id, handle);
            true
        }
        _ => false,
    }
}

pub(super) fn set_logical_size(
    backend: &mut AndroidBackend,
    id: EltId,
    width: i32,
    height: i32,
) {
    let changed = {
        let state = backend.scroll_bar_state(id);
        let width = width.max(0);
        let height = height.max(0);
        if state.width != width || state.height != height {
            state.width = width;
            state.height = height;
            true
        } else {
            false
        }
    };
    if changed {
        if let Some(handle) = backend.id_to_handle.get(&id).copied() {
            redraw(backend, id, handle);
        }
    }
}

pub(in crate::ports::android) fn set_enabled(backend: &mut AndroidBackend, id: EltId, handle: u64, enabled: bool) {
    backend.scroll_bar_state(id).enabled = enabled;
    redraw(backend, id, handle);
}

fn blend_alpha(fg: Color, bg: Color, t: f32) -> Color {
    crate::theme::blend(bg, fg, t.clamp(0.0, 1.0))
}

pub(in crate::ports::android) fn redraw(backend: &mut AndroidBackend, id: EltId, handle: u64) {
    let state = backend.scroll_bar_state(id).clone();
    let (w, h) = (state.width, state.height);
    if w <= 0 || h <= 0 {
        return;
    }
    let theme = backend.theme_snapshot().clone();
    let Some(host) = backend.host() else {
        return;
    };
    let mut canvas = Canvas::with_theme(w, h, theme.clone());
    let bg = state.bg_color.unwrap_or(theme.palette.background);
    if state.bg_color.is_some() {
        canvas.clear(bg);
    }
    let Some(g) = geometry(&state) else {
        if let Ok(data) = encode_commands(&canvas.commands) {
            let _ = host.set_canvas(handle, w, h, data);
        }
        return;
    };
    let alpha = if state.enabled { 1.0 } else { 130.0 / 255.0 };
    let track_color = blend_alpha(theme.palette.border, bg, (110.0 / 255.0) * alpha);
    let thumb_color = blend_alpha(
        state.thumb_color.unwrap_or(theme.palette.muted_foreground),
        bg,
        alpha,
    );
    let track_r = (g.track_w.min(g.track_h) / 2.0).round() as i32;
    canvas.set_fill(track_color);
    canvas.fill_round_rect(
        g.track_x.round() as i32,
        g.track_y.round() as i32,
        g.track_w.round() as i32,
        g.track_h.round() as i32,
        track_r,
    );
    let thumb_r = (g.thumb_w.min(g.thumb_h) / 2.0).round() as i32;
    canvas.set_fill(thumb_color);
    canvas.fill_round_rect(
        g.thumb_x.round() as i32,
        g.thumb_y.round() as i32,
        g.thumb_w.round() as i32,
        g.thumb_h.round() as i32,
        thumb_r,
    );
    match encode_commands(&canvas.commands) {
        Ok(data) => {
            if let Err(err) = host.set_canvas(handle, w, h, data) {
                support::log_error(&format!("scroll bar setCanvas failed: {err}"));
            }
        }
        Err(err) => support::log_error(&format!("scroll bar canvas rejected: {err}")),
    }
}

pub(in crate::ports::android) fn handle_input(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    input: &InputEvent,
) -> Option<i64> {
    match input {
        InputEvent::MouseDown { x, y, .. } => {
            let state = backend.scroll_bar_state(id);
            state.down_x = *x as f64;
            state.down_y = *y as f64;
            state.moved = false;
            if let Some(g) = geometry(state) {
                let fx = *x as f64;
                let fy = *y as f64;
                let inside = fx >= g.thumb_x
                    && fx <= g.thumb_x + g.thumb_w
                    && fy >= g.thumb_y
                    && fy <= g.thumb_y + g.thumb_h;
                if inside {
                    state.grabbing = true;
                    let coord = if state.horizontal { fx } else { fy };
                    let start = if state.horizontal { g.thumb_x } else { g.thumb_y };
                    state.grab_offset = coord - start;
                } else {
                    state.grabbing = false;
                }
            }
            None
        }
        InputEvent::MouseMove { x, y } => {
            let state = backend.scroll_bar_state(id);
            if ((*x as f64) - state.down_x).abs() > 8.0
                || ((*y as f64) - state.down_y).abs() > 8.0
            {
                state.moved = true;
            }
            if !state.grabbing {
                return None;
            }
            let Some(g) = geometry(state) else { return None };
            let coord = if state.horizontal { *x as f64 } else { *y as f64 };
            let (track_start, track_len, thumb_len) = if state.horizontal {
                (g.track_x, g.track_w, g.thumb_w)
            } else {
                (g.track_y, g.track_h, g.thumb_h)
            };
            let travel = (track_len - thumb_len).max(0.0);
            let pos = if travel > 0.0 {
                (coord - track_start - state.grab_offset) / travel
            } else {
                0.0
            };
            let new_value = value_at(state, pos);
            if new_value != state.value {
                state.value = new_value;
                redraw(backend, id, handle);
                return Some(new_value);
            }
            None
        }
        InputEvent::MouseUp { x, y, .. } => {
            let state = backend.scroll_bar_state(id);
            let was_grabbing = state.grabbing;
            let moved = state.moved;
            state.grabbing = false;
            if was_grabbing || moved {
                return None;
            }
            let Some(g) = geometry(state) else { return None };
            let coord = if state.horizontal { *x as f64 } else { *y as f64 };
            let thumb_start = if state.horizontal { g.thumb_x } else { g.thumb_y };
            let thumb_end = thumb_start + if state.horizontal { g.thumb_w } else { g.thumb_h };
            let new_value = if coord < thumb_start {
                page_value(state, false)
            } else if coord > thumb_end {
                page_value(state, true)
            } else {
                state.value
            };
            if new_value != state.value {
                state.value = new_value;
                redraw(backend, id, handle);
                return Some(new_value);
            }
            None
        }
        _ => None,
    }
}

pub(in crate::ports::android) fn query(
    backend: &AndroidBackend,
    id: EltId,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let horizontal = backend.scroll_bar_horizontal(id);
    Some(match (what, horizontal) {
        (QueryKind::SizeHint, true) => (100, 16),
        (QueryKind::SizeHint, false) => (16, 100),
        (QueryKind::MinSizeHint, true) => (40, 16),
        (QueryKind::MinSizeHint, false) => (16, 40),
    })
}
