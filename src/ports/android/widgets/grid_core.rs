//! Shared state and interaction core for the native table and tree grids:
//! touch sampling/fling, scroll/accessibility paging, frame backpressure and
//! shared layout metrics. Table/tree keep their own columns, rows/nodes and
//! selection semantics; the mechanics below are identical for both.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime, NativeEvent};
use super::super::support::{self, guard_if, guard_some, when};
use super::grid::{self, GridBase, HEADER_HEIGHT_DP};
use crate::types::{PropKind, PropValue};
use std::collections::VecDeque;
use std::time::Instant;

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

pub(in crate::ports::android) struct GridCore {
    pub base: GridBase,
    pub touch: TouchState,
    pub header_visible: bool,
    pub show_grid: bool,
    pub no_selection: bool,
    pub row_height_dp: f32,
    pub widths: Vec<i32>,
    pub doc_width: i32,
    pub frame_in_flight: bool,
    pub frame_dirty: bool,
    pub frame_reject_streak: u32,
    pub frame_retry_scheduled: bool,
}

pub(super) enum RejectPlan {
    Immediate, Delayed(i64), Idle,
}

impl GridCore {
    pub(super) fn new(base: GridBase, show_grid: bool) -> Self {
        Self {
            base, touch: TouchState::default(), header_visible: true, show_grid, no_selection: false,
            row_height_dp: 44.0, widths: Vec::new(), doc_width: 0, frame_in_flight: false, frame_dirty: false,
            frame_reject_streak: 0, frame_retry_scheduled: false,
        }
    }

    pub(super) fn header_height(&self, density: f32) -> i32 {
        if self.header_visible { grid::dp(density, HEADER_HEIGHT_DP).max(1) } else { 0 }
    }

    pub(super) fn row_height_px(&self, density: f32) -> i32 {
        sat_round_nonnegative(self.row_height_dp as f64 * density as f64)
    }

    pub(super) fn begin_draw(&mut self) -> bool {
        if self.frame_in_flight {
            self.frame_dirty = true;
            false
        } else {
            true
        }
    }

    pub(super) fn finish_draw(&mut self, newly_sent: Vec<(u64, i32, i32)>) {
        self.frame_in_flight = true;
        self.frame_dirty = false;
        newly_sent.into_iter().for_each(|(key, w, h)| { self.base.sent_images.insert(key, (w, h)); });
    }

    pub(super) fn on_rejected(&mut self, cache_miss: bool) -> RejectPlan {
        const MAX_RETRIES: u32 = 3;
        self.frame_in_flight = false;
        self.frame_dirty = true;
        self.base.sent_images.clear();
        if cache_miss {
            self.frame_reject_streak = 0;
            RejectPlan::Immediate
        } else if self.frame_retry_scheduled {
            RejectPlan::Idle
        } else {
            self.frame_reject_streak = self.frame_reject_streak.saturating_add(1);
            if self.frame_reject_streak <= MAX_RETRIES {
                let delay = match self.frame_reject_streak {
                    1 => 100, 2 => 500, _ => 2000,
                };
                self.frame_retry_scheduled = true;
                RejectPlan::Delayed(delay)
            } else {
                RejectPlan::Idle
            }
        }
    }

    pub(super) fn retry_ready(&mut self) -> bool {
        self.frame_retry_scheduled = false;
        self.frame_dirty && !self.frame_in_flight
    }

    pub(super) fn frame_drawn(&mut self) -> bool {
        guard_if!(!self.frame_in_flight, false);
        self.frame_in_flight = false;
        self.frame_reject_streak = 0;
        let dirty = self.frame_dirty;
        self.frame_dirty = false;
        dirty
    }
}

pub(super) fn sat_add(a: i32, b: i32) -> i32 {
    (a as i64).saturating_add(b as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

pub(super) fn sat_nonnegative(value: i64) -> i32 {
    if value <= 0 {
        0
    } else if value >= i32::MAX as i64 { i32::MAX } else {
        value as i32
    }
}

pub(super) fn sat_round_nonnegative(value: f64) -> i32 {
    if !(value > 0.0) || value.is_nan() {
        0
    } else if value >= i32::MAX as f64 { i32::MAX } else {
        value.round() as i32
    }
}

fn post_touch_event(host: &HostRuntime, handle: u64, action: i32, value: u64, delay: i64) {
    let _ = host.post_ui_delayed(delay, move |_env, host| {
        host.shared.push_event(NativeEvent::Touch(handle, action, value as f64, 0.0, 0));
        Ok(())
    });
}

pub(super) fn record_touch_sample(touch: &mut TouchState, x: f32, y: f32, time_ms: i64) {
    if let Some((prev_t, _, _)) = touch.samples.back().copied() {
        when!(time_ms.saturating_sub(prev_t) > 40, touch.samples.clear(););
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
    guard_some!((last_t, last_x, last_y) = touch.samples.back().copied());
    guard_some!((prev_t, _, _) = touch.samples.iter().rev().nth(1).copied());
    guard_if!(last_t.saturating_sub(prev_t) > 40, (0.0, 0.0));
    guard_some!((first_t, first_x, first_y) = touch.samples.front().copied());
    let dt = (last_t - first_t) as f32 / 1000.0;
    guard_if!(dt <= 0.0001, (0.0, 0.0));
    ((last_x - first_x) / dt, (last_y - first_y) / dt)
}

pub(super) fn cancel_fling(touch: &mut TouchState) {
    touch.fling_generation = touch.fling_generation.wrapping_add(1);
    touch.fling_active = false;
    touch.fling_last = None;
}

pub(super) fn abort_pending_single(touch: &mut TouchState) {
    touch.single_generation = touch.single_generation.wrapping_add(1);
    touch.pending_single = None;
}

pub(super) fn schedule_retry(host: &HostRuntime, delay: i64, handle: u64) -> bool {
    host.post_ui_delayed(delay, move |_env, host| {
        host.shared.push_event(NativeEvent::GridRetry(handle));
        Ok(())
    }).is_ok()
}

pub(super) fn start_fling(core: &mut GridCore, host: &HostRuntime, vx: f32, vy: f32) {
    let min_v = host.min_fling_velocity.max(1.0);
    let max_v = host.max_fling_velocity.max(min_v);
    guard_if!(vx.abs() < min_v && vy.abs() < min_v);
    let vx = vx.clamp(-max_v, max_v);
    let vy = vy.clamp(-max_v, max_v);
    guard_if!(core.base.max_scroll_x <= 0 && core.base.max_scroll_y <= 0);
    core.touch.fling_generation = core.touch.fling_generation.wrapping_add(1);
    let generation = core.touch.fling_generation;
    core.touch.fling_active = true;
    core.touch.fling_vx = vx;
    core.touch.fling_vy = vy;
    core.touch.fling_last = Some(Instant::now());
    post_touch_event(host, core.base.handle, 97, generation, 16);
}

pub(super) fn handle_fling_tick(core: &mut GridCore, host: &HostRuntime, generation: u64) -> bool {
    guard_if!(!core.touch.fling_active || core.touch.fling_generation != generation, false);
    if !core.base.enabled {
        cancel_fling(&mut core.touch);
        return false;
    }
    let min_v = host.min_fling_velocity.max(1.0);
    let now = Instant::now();
    let dt = core.touch.fling_last.map(|last| now.duration_since(last).as_secs_f32()).unwrap_or(0.016).clamp(0.0, 0.5);
    core.touch.fling_last = Some(now);
    let dx = core.touch.fling_vx * dt;
    let dy = core.touch.fling_vy * dt;
    let max_x = core.base.max_scroll_x;
    let max_y = core.base.max_scroll_y;
    let changed = core.base.set_scroll_offsets(core.base.scroll_x as i64 + dx.round() as i64,
        core.base.scroll_y as i64 + dy.round() as i64);
    let decay = (-4.2f32 * dt).exp();
    core.touch.fling_vx *= decay;
    core.touch.fling_vy *= decay;
    let blocked_x = (core.base.scroll_x <= 0 && core.touch.fling_vx < 0.0)
        || (core.base.scroll_x >= max_x && core.touch.fling_vx > 0.0);
    let blocked_y = (core.base.scroll_y <= 0 && core.touch.fling_vy < 0.0)
        || (core.base.scroll_y >= max_y && core.touch.fling_vy > 0.0);
    when!(blocked_x, core.touch.fling_vx = 0.0;);
    when!(blocked_y, core.touch.fling_vy = 0.0;);
    let stop = (core.touch.fling_vx.abs() < min_v && core.touch.fling_vy.abs() < min_v) || (blocked_x && blocked_y);
    if stop {
        core.touch.fling_active = false;
        core.touch.fling_last = None;
    }
    when!(!stop, post_touch_event(host, core.base.handle, 97, generation, 16););
    changed
}

pub(super) fn scroll_wheel(core: &mut GridCore, density: f32, h: f32, v: f32) -> bool {
    guard_if!(!core.base.enabled, false);
    cancel_fling(&mut core.touch);
    let step = grid::dp(density, 48.0).max(1) as f32;
    let dx = (-(h as f64) * step as f64).round() as i64;
    let dy = (-(v as f64) * step as f64).round() as i64;
    core.base.set_scroll_offsets(core.base.scroll_x as i64 + dx, core.base.scroll_y as i64 + dy)
}

pub(super) fn a11y_scroll_page(core: &mut GridCore, density: f32, forward: bool) -> bool {
    guard_if!(!core.base.enabled, false);
    cancel_fling(&mut core.touch);
    let before_x = core.base.scroll_x;
    let before_y = core.base.scroll_y;
    if core.base.max_scroll_y > 0 {
        let page_y = (core.base.height - core.header_height(density)).max(1);
        let dy = if forward { page_y } else { -page_y } as i64;
        core.base.set_scroll_offsets(core.base.scroll_x as i64, core.base.scroll_y as i64 + dy);
    }
    if core.base.scroll_y == before_y && core.base.max_scroll_x > 0 {
        let page_x = core.base.width.max(1);
        let dx = if forward { page_x } else { -page_x } as i64;
        core.base.set_scroll_offsets(core.base.scroll_x as i64 + dx, core.base.scroll_y as i64);
    }
    core.base.scroll_x != before_x || core.base.scroll_y != before_y
}

pub(super) fn header_column_at(widths: &[i32], doc_x: i32) -> i32 {
    guard_if!(doc_x < 0, -1);
    let mut x = 0i32;
    for (i, width) in widths.iter().enumerate() {
        let width = (*width).max(0);
        guard_if!(width > 0 && doc_x >= x && doc_x < sat_add(x, width), i as i32);
        x = sat_add(x, width);
    }
    -1
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CommonEdit {
    Relayout, Redraw, RedrawWithCells,
}

pub(super) fn apply_common_property(core: &mut GridCore, prop: PropKind, value: &PropValue) -> Option<CommonEdit> {
    use CommonEdit::*;
    match (prop, value) {
        (PropKind::Header, PropValue::Bool(show)) => {
            core.header_visible = *show;
            Some(Relayout)
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            core.show_grid = *show;
            Some(Redraw)
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            core.row_height_dp = (*height).clamp(0, i32::MAX as i64) as f32;
            Some(Relayout)
        }
        (PropKind::NoSelection, PropValue::Bool(no)) => {
            core.no_selection = *no;
            Some(Redraw)
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            core.base.show_scroll_bars = *show;
            Some(RedrawWithCells)
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            core.base.set_grid_text_color(api::argb_rgb(r, g, b), inherit);
            Some(Redraw)
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            core.base.set_grid_background_color(api::argb_rgb(r, g, b), inherit);
            Some(Redraw)
        }
        _ => None,
    }
}

// Touch state machine shared by table and tree. The bool returned by
// `move_touch` means the caller should schedule a repaint.

pub(super) fn touch_down(core: &mut GridCore, host: &HostRuntime, x: f32, y: f32, time_ms: i64) -> Option<u64> {
    guard_if!(!core.base.enabled, None);
    cancel_fling(&mut core.touch);
    core.touch.gesture_generation = core.touch.gesture_generation.wrapping_add(1);
    let generation = core.touch.gesture_generation;
    core.touch.active = true;
    core.touch.down_x = x;
    core.touch.down_y = y;
    core.touch.last_x = x;
    core.touch.last_y = y;
    core.touch.dragging = false;
    core.touch.moved = false;
    core.touch.long_press_fired = false;
    core.touch.header_touch = core.header_visible && y < core.header_height(host.density) as f32;
    core.touch.samples.clear();
    record_touch_sample(&mut core.touch, x, y, time_ms);
    let handle = core.base.handle;
    when!(handle != 0, post_touch_event(host, handle, 99, generation, host.long_press_timeout_ms.max(1)););
    Some(generation)
}

pub(super) fn touch_move(core: &mut GridCore, host: &HostRuntime, x: f32, y: f32, time_ms: i64) -> bool {
    guard_if!(!core.touch.active, false);
    record_touch_sample(&mut core.touch, x, y, time_ms);
    let dx_abs = (x - core.touch.down_x).abs();
    let dy_abs = (y - core.touch.down_y).abs();
    let slop = host.touch_slop_px.max(1.0);
    if !core.touch.dragging && !core.touch.moved && (dx_abs > slop || dy_abs > slop) {
        core.touch.moved = true;
        core.touch.gesture_generation = core.touch.gesture_generation.wrapping_add(1);
        abort_pending_single(&mut core.touch);
        if core.base.max_scroll_x > 0 || core.base.max_scroll_y > 0 {
            core.touch.dragging = true;
            core.touch.header_touch = false;
            core.touch.last_x = core.touch.down_x;
            core.touch.last_y = core.touch.down_y;
        }
    }
    guard_if!(!core.touch.dragging, false);
    let delta_x = x - core.touch.last_x;
    let delta_y = y - core.touch.last_y;
    core.touch.last_x = x;
    core.touch.last_y = y;
    core.base.set_scroll_offsets(core.base.scroll_x as i64 - delta_x.round() as i64,
        core.base.scroll_y as i64 - delta_y.round() as i64)
}

pub(super) fn touch_pointer_changed(core: &mut GridCore, action: i32, x: f32, y: f32, time_ms: i64) {
    guard_if!(!core.touch.active);
    core.touch.gesture_generation = core.touch.gesture_generation.wrapping_add(1);
    abort_pending_single(&mut core.touch);
    core.touch.moved = true;
    if action == 5 {
        core.touch.down_x = x;
        core.touch.down_y = y;
        core.touch.last_x = x;
        core.touch.last_y = y;
        core.touch.samples.clear();
        record_touch_sample(&mut core.touch, x, y, time_ms);
    }
}

pub(super) struct TouchRelease {
    pub was_dragging: bool,
    pub moved: bool,
    pub header_touch: bool,
    pub long_press_fired: bool,
    pub down_x: f32,
    pub down_y: f32,
    pub velocity: (f32, f32),
}

pub(super) fn touch_release(core: &mut GridCore, action: i32, x: f32, y: f32, time_ms: i64) -> Option<TouchRelease> {
    guard_if!(!core.touch.active, None);
    when!(action == 1, record_touch_sample(&mut core.touch, x, y, time_ms););
    let release = TouchRelease {
        was_dragging: core.touch.dragging, moved: core.touch.moved, header_touch: core.touch.header_touch,
        long_press_fired: core.touch.long_press_fired, down_x: core.touch.down_x, down_y: core.touch.down_y,
        velocity: touch_velocity(&core.touch),
    };
    core.touch.gesture_generation = core.touch.gesture_generation.wrapping_add(1);
    core.touch.active = false;
    core.touch.dragging = false;
    core.touch.moved = false;
    core.touch.header_touch = false;
    core.touch.long_press_fired = false;
    Some(release)
}

pub(super) fn long_press_position(core: &mut GridCore, generation: u64) -> Option<(f32, f32, bool)> {
    if !core.base.enabled || core.touch.long_press_fired || core.touch.dragging || core.touch.moved
        || !core.touch.active || core.touch.gesture_generation != generation
    {
        return None;
    }
    core.touch.long_press_fired = true;
    Some((core.touch.down_x, core.touch.down_y, core.touch.header_touch))
}

pub(super) fn single_tap_pending(core: &mut GridCore, generation: u64) -> Option<i32> {
    core.touch.pending_single.filter(|pending| pending.generation == generation).map(|pending| {
            core.touch.pending_single = None;
            pending.row
        })
}

pub(super) struct TapClassification {
    pub double: bool,
    pub previous: Option<i32>,
}

pub(super) fn classify_tap(core: &mut GridCore, host: &HostRuntime, row: i32, down_x: f32, down_y: f32,
) -> TapClassification {
    let now = Instant::now();
    let timeout = std::time::Duration::from_millis(host.double_tap_timeout_ms.max(1) as u64);
    let slop = (host.touch_slop_px * 2.0).max(1.0);
    let mut double = false;
    let mut previous = None;
    if let Some(pending) = core.touch.pending_single.take() {
        if pending.row == row && now.duration_since(pending.when) <= timeout && (down_x - pending.down_x).abs() <= slop
            && (down_y - pending.down_y).abs() <= slop
        {
            core.touch.single_generation = core.touch.single_generation.wrapping_add(1);
            double = true;
        } else {
            core.touch.single_generation = core.touch.single_generation.wrapping_add(1);
            previous = Some(pending.row);
        }
    }
    TapClassification { double, previous }
}

pub(super) fn schedule_single_tap(core: &mut GridCore, host: &HostRuntime, row: i32, down_x: f32, down_y: f32) {
    let generation = core.touch.single_generation.wrapping_add(1);
    core.touch.single_generation = generation;
    core.touch.pending_single = Some(PendingTap { generation, row, down_x, down_y, when: Instant::now(), });
    let handle = core.base.handle;
    when!(handle != 0, post_touch_event(host, handle, 98, generation, host.double_tap_timeout_ms.max(1)););
}

pub(super) fn focus_grid_if_needed(host: &HostRuntime, handle: Option<u64>) {
    let Some(handle) = handle else { return };
    guard_if!(bridge::focus_within(host, handle) || bridge::pending_focus_within(host, handle));
    let _ = host.post_ui(move |env, host| {
        if let Some(view) = host.view_ref(handle) {
            let _ = api::j_bool!(env, &view, "android/view/View", "requestFocus", "()Z", &[]);
        }
        Ok(())
    });
}

pub(super) fn deliver_frame(host: &HostRuntime, core: &mut GridCore, width: i32, height: i32,
    encoded: Result<(Vec<u8>, Vec<(u64, i32, i32)>), String>, label: &str) {
    match encoded {
        Ok((data, newly_sent)) => match host.set_canvas_px(core.base.canvas_handle, width, height, data) {
            Ok(()) => core.finish_draw(newly_sent),
            Err(err) => support::log_error(&format!("{label} setCanvasPx failed: {err}")),
        }, Err(err) => support::log_error(&format!("{label} canvas rejected: {err}")),
    }
}

pub(super) fn draw_header<'a>(canvas: &mut super::grid_canvas::GridCanvas<'a>, core: &GridCore,
    theme: &super::super::theme::AndroidTheme, density: f32, column_count: usize,
    mut title: impl FnMut(usize) -> (&'a str, i32)) {
    let base = &core.base;
    let header_height = core.header_height(density);
    guard_if!(!core.header_visible || header_height <= 0);
    let default_fg = base.grid_text_color(theme);
    let grid_line = (density * 0.5).round().max(1.0) as i32;
    let header_width = core.doc_width.max(sat_add(base.scroll_x, base.width));
    canvas.fill_rect(0, 0, header_width.max(1), header_height, base.header_background_color(theme));
    canvas.push_clip(0, 0, base.width, header_height);
    let mut x = 0i32;
    for column in 0..column_count {
        let column_width = core.widths.get(column).copied().unwrap_or(0).max(0);
        guard_if!(column_width <= 0, continue);
        let (name, align) = title(column);
        let pad = grid::dp(density, 4.0);
        canvas.text_box((sat_add(x, pad) - base.scroll_x) as f32, 0.0,
            sat_add(column_width, -grid::dp(density, 8.0)).max(1) as f32, header_height as f32, name, align, false,
            default_fg, grid::CELL_FONT_SP, true);
        let column_right = sat_add(x, column_width);
        if core.show_grid && column + 1 < column_count && column_width > 1 {
            canvas.fill_rect(column_right - grid_line - base.scroll_x, 0, grid_line, header_height,
                base.grid_line_color(theme));
        }
        x = column_right;
    }
    if core.show_grid {
        canvas.fill_rect(0, (header_height - grid_line).max(0), header_width.max(1), grid_line,
            base.grid_line_color(theme));
    }
    canvas.pop_clip();
}


pub(super) type A11yNode = (i32, String, i32, i32, i32, i32, i32);

pub(super) fn header_accessibility<'a>(core: &GridCore, density: f32, count: usize,
    mut title: impl FnMut(usize) -> &'a str) -> Vec<A11yNode> {
    const HEADER_ID_BASE: i32 = 0x4000_0000;
    let base = &core.base;
    let view_w = base.width.max(0);
    let view_h = base.height.max(0);
    guard_if!(view_w <= 0 || view_h <= 0, Vec::new());
    let header_height = core.header_height(density);
    guard_if!(!core.header_visible || header_height <= 0, Vec::new());
    let base_flags = if base.enabled { grid::A11Y_FLAG_ENABLED } else { 0 };
    let mut nodes = Vec::new();
    let mut x = 0i32;
    for column in 0..count {
        let width = core.widths.get(column).copied().unwrap_or(0).max(0);
        guard_if!(width <= 0, continue);
        let doc_right = sat_add(x, width);
        let left = sat_add(x, -base.scroll_x);
        let right = sat_add(doc_right, -base.scroll_x);
        let vis_left = left.max(0);
        let vis_right = right.min(view_w);
        if vis_right > vis_left {
            let name = title(column).trim();
            let description = if name.is_empty() {
                format!("Column {}", column + 1)
            } else {
                format!("Column {}: {name}", column + 1)
            };
            nodes.push((HEADER_ID_BASE + column as i32, description, vis_left, 0, vis_right, header_height,
                base_flags | grid::A11Y_FLAG_CLICKABLE));
        }
        x = doc_right;
    }
    nodes
}

macro_rules! grid_lifecycle {
    ($map:ident) => {
        pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId) {
            if let Some(state) = backend.$map.remove(&id) {
                if_some!(host = backend.host.as_ref(), grid::destroy_grid_base(host, &state.core.base););
            }
        }

        pub(super) fn apply_geometry(backend: &mut AndroidBackend, id: EltId, handle: u64, rect: crate::types::Rect,
        ) -> bool {
            guard_some!(host = backend.host.clone());
            let density = backend.density;
            guard_if!(super::splitter::is_pane_descendant(backend, id), super::splitter::apply_child_geometry(backend, id, handle, rect));
            guard_some!(state = backend.$map.get_mut(&id));
            grid::apply_grid_geometry(&host, &mut state.core.base, handle, rect, density);
            relayout(backend, id);
            true
        }

        pub(super) fn query(what: crate::types::QueryKind) -> Option<(i32, i32)> {
            Some(match what {
                crate::types::QueryKind::SizeHint => (200, 150), crate::types::QueryKind::MinSizeHint => (80, 60),
            })
        }

        pub(in crate::ports::android) fn resize(backend: &mut AndroidBackend, id: EltId) { relayout(backend, id); }

        pub(in crate::ports::android) fn on_frame_rejected(backend: &mut AndroidBackend, id: EltId, cache_miss: bool) {
            guard_some!(host = backend.host.clone());
            let (plan, handle) = {
                guard_some!(state = backend.$map.get_mut(&id));
                (state.core.on_rejected(cache_miss), state.core.base.handle)
            };
            match plan {
                grid_core::RejectPlan::Immediate => redraw(backend, id), grid_core::RejectPlan::Delayed(delay) => {
                    if !grid_core::schedule_retry(&host, delay, handle) {
                        if_some!(state = backend.$map.get_mut(&id), state.core.frame_retry_scheduled = false;);
                    }
                }
                grid_core::RejectPlan::Idle => {}
            }
        }

        pub(in crate::ports::android) fn retry_redraw(backend: &mut AndroidBackend, id: EltId) {
            let should_redraw = backend.$map.get_mut(&id).is_some_and(|state| state.core.retry_ready());
            when!(should_redraw, redraw(backend, id););
        }

        pub(in crate::ports::android) fn on_frame_drawn(backend: &mut AndroidBackend, id: EltId) {
            let dirty = backend.$map.get_mut(&id).is_some_and(|state| state.core.frame_drawn());
            when!(dirty, redraw(backend, id););
        }

        pub(in crate::ports::android) fn clear_accessibility(backend: &mut AndroidBackend, id: EltId) {
            guard_some!(host = backend.host.clone());
            guard_some!(handle = backend.$map.get(&id).map(|state| state.core.base.handle));
            grid::clear_accessibility(&host, handle);
        }

        pub(in crate::ports::android) fn schedule_repaint(backend: &mut AndroidBackend, id: EltId) {
            backend.dirty_grids.insert(id);
        }
    };
}
pub(crate) use grid_lifecycle;

macro_rules! grid_scroll_handlers {
    ($map:ident, $repaint:ident) => {
        pub(in crate::ports::android) fn handle_fling_tick(backend: &mut AndroidBackend, id: EltId, generation: u64) {
            guard_some!(host = backend.host.clone());
            let changed = backend.$map.get_mut(&id)
                .is_some_and(|state| grid_core::handle_fling_tick(&mut state.core, &host, generation));
            when!(changed, schedule_repaint(backend, id););
        }

        pub(in crate::ports::android) fn handle_scroll(backend: &mut AndroidBackend, id: EltId, _x: i32, _y: i32,
            h: f32, v: f32) {
            let density = backend.density;
            let changed = backend.$map.get_mut(&id)
                .is_some_and(|state| grid_core::scroll_wheel(&mut state.core, density, h, v));
            when!(changed, schedule_repaint(backend, id););
        }

        fn a11y_scroll_page(backend: &mut AndroidBackend, id: EltId, forward: bool) {
            let density = backend.density;
            let changed = backend.$map.get_mut(&id)
                .is_some_and(|state| grid_core::a11y_scroll_page(&mut state.core, density, forward));
            when!(changed, $repaint(backend, id););
        }
    };
}
pub(crate) use grid_scroll_handlers;

macro_rules! grid_flush_pending_tap {
    ($map:ident, $emit:ident) => {
        fn flush_pending_single_tap(backend: &mut AndroidBackend, id: EltId) {
            let pending = backend.$map.get_mut(&id).and_then(|state| {
                state.core.touch.single_generation = state.core.touch.single_generation.wrapping_add(1);
                state.core.touch.pending_single.take()
            });
            if_some!(pending = pending, $emit(backend, id, pending.row););
        }
    };
}
pub(crate) use grid_flush_pending_tap;

macro_rules! grid_a11y_action {
    ($map:ident, $click:ident) => {
        pub(in crate::ports::android) fn handle_accessibility_action(backend: &mut AndroidBackend, id: EltId,
            virtual_id: i32, action: i32) {
            const HEADER_ID_BASE: i32 = 0x4000_0000;
            if virtual_id == -1 {
                match action {
                    grid::A11Y_ACTION_SCROLL_FORWARD => a11y_scroll_page(backend, id, true),
                    grid::A11Y_ACTION_SCROLL_BACKWARD => a11y_scroll_page(backend, id, false), _ => {}
                }
                return;
            }
            if virtual_id >= HEADER_ID_BASE {
                let column = virtual_id - HEADER_ID_BASE;
                let valid = backend.$map.get(&id).is_some_and(|state| column >= 0
                    && (column as usize) < state.display_columns.len());
                when!(action == grid::A11Y_ACTION_CLICK && valid,
                    backend.fire_event(id, Event::HeaderClicked(column as usize)););
                return;
            }
            $click(backend, id, virtual_id, action);
        }
    };
}
pub(crate) use grid_a11y_action;

macro_rules! grid_touch_handler {
    ($map:ident, $emit_single:ident, $row_tap:ident, $context_row:ident) => {
        pub(in crate::ports::android) fn handle_touch(backend: &mut AndroidBackend, id: EltId, action: i32, x: f64,
            y: f64, time_ms: i64) {
            let density = backend.density;
            let x_raw = x;
            let x = x as f32;
            let y = y as f32;
            guard_some!(host = backend.host.clone());
            if action == 97 {
                handle_fling_tick(backend, id, x_raw as u64);
                return;
            }
            if action == 98 {
                let pending = backend.$map.get_mut(&id)
                    .and_then(|state| grid_core::single_tap_pending(&mut state.core, x_raw as u64));
                if_some!(row = pending, $emit_single(backend, id, row););
                return;
            }
            match action {
                0 => {
                    grid_core::focus_grid_if_needed(&host, backend.id_to_handle.get(&id).copied());
                    if_some!(state = backend.$map.get_mut(&id),
                        grid_core::touch_down(&mut state.core, &host, x, y, time_ms););
                }
                2 => {
                    let scrolled = backend.$map.get_mut(&id)
                        .is_some_and(|state| grid_core::touch_move(&mut state.core, &host, x, y, time_ms));
                    when!(scrolled, schedule_repaint(backend, id););
                }
                5 | 6 => {
                    if_some!(state = backend.$map.get_mut(&id),
                        grid_core::touch_pointer_changed(&mut state.core, action, x, y, time_ms););
                }
                99 => {
                    let generation = x_raw as u64;
                    let Some((down_x, down_y, header_touch)) = backend.$map.get_mut(&id)
                        .and_then(|state| grid_core::long_press_position(&mut state.core, generation)) else {
                        return;
                    };
                    let (scroll_x, scroll_y) = backend.$map.get(&id)
                        .map(|state| (state.core.base.scroll_x, state.core.base.scroll_y)).unwrap_or((0, 0));
                    let doc_x = scroll_x as f32 + down_x;
                    let doc_y = scroll_y as f32 + down_y;
                    let row = $context_row(backend, id, density, doc_x as i32, doc_y as i32, header_touch);
                    let x_dp = (doc_x / density).round() as i32;
                    let y_dp = (doc_y / density).round() as i32;
                    backend.fire_event(id, Event::ContextMenuRequest { row, x: Some(x_dp), y: Some(y_dp) });
                }
                1 | 3 => {
                    let release = backend.$map.get_mut(&id)
                        .and_then(|state| grid_core::touch_release(&mut state.core, action, x, y, time_ms));
                    let Some(release) = release else { return };
                    if action == 3 {
                        if_some!(state = backend.$map.get_mut(&id),
                            grid_core::abort_pending_single(&mut state.core.touch););
                        return;
                    }
                    if release.was_dragging {
                        if_some!(state = backend.$map.get_mut(&id),
                            grid_core::start_fling(&mut state.core, &host, -release.velocity.0, -release.velocity.1););
                        return;
                    }
                    guard_if!(release.moved || release.long_press_fired);
                    let (scroll_x, scroll_y) = backend.$map.get(&id)
                        .map(|state| (state.core.base.scroll_x, state.core.base.scroll_y)).unwrap_or((0, 0));
                    let doc_x = (x + scroll_x as f32).round() as i32;
                    let doc_y = (y + scroll_y as f32).round() as i32;
                    if release.header_touch {
                        flush_pending_single_tap(backend, id);
                        let column = backend.$map.get(&id)
                            .map(|state| grid_core::header_column_at(&state.core.widths, doc_x)).unwrap_or(-1);
                        let columns = backend.$map.get(&id).map(|state| state.display_columns.len()).unwrap_or(0);
                        when!(column >= 0 && (column as usize) < columns,
                            backend.fire_event(id, Event::HeaderClicked(column as usize)););
                    } else {
                        let row = backend.$map.get(&id).map(|state| hit_row_at(state, density, doc_x, doc_y))
                            .unwrap_or(-1);
                        $row_tap(backend, id, row, doc_x, release.down_x, release.down_y);
                    }
                }
                _ => {}
            }
        }
    };
}
pub(crate) use grid_touch_handler;
