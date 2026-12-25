//! `<GroupBox>` drawn from a Rust-generated display list.
//!
//! The Java side is the generic `NativeCanvasView` (the same display-list
//! shell used by self-drawn widgets): one compact command buffer per repaint,
//! decoded and executed by Android Canvas in Java.

use super::super::android_api as api;
use super::super::bridge::HostRuntime;
use super::super::support;
use super::super::AndroidBackend;
use super::self_drawn::encode_commands;
use crate::canvas::Canvas;
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue, Rect};
use jni::objects::JValue;

#[derive(Clone, Debug)]
pub(in crate::ports::android) struct State {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub fill: Option<Color>,
    pub title_color: Option<Color>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            title: String::new(),
            width: 0,
            height: 0,
            fill: None,
            title_color: None,
        }
    }
}

fn apply_geometry(host: &HostRuntime, handle: u64, rect: Rect, density: f32) {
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
    let created = super::create_canvas_view(
        backend,
        handle,
        parent_handle,
        window_handle,
        "Group box",
        false,
        false,
        true,
    );
    if created {
        if let Some(host) = backend.host.as_ref() {
            let _ = host.post_ui(move |env, host| {
                if let Some(view) = host.view_ref(handle) {
                    let _ = api::call_void(
                        env,
                        &view,
                        "android/view/View",
                        "setImportantForAccessibility",
                        "(I)V",
                        &[JValue::Int(1)],
                    );
                }
                Ok(())
            });
        }
    }
    created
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
                let state = backend.group_box_state(id);
                state.width = rect.width.max(0);
                state.height = rect.height.max(0);
            }
            redraw(backend, id, handle);
            true
        }
        (PropKind::Title, PropValue::Text(title)) | (PropKind::Text, PropValue::Text(title)) => {
            backend.group_box_state(id).title = title.clone();
            redraw(backend, id, handle);
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            backend.group_box_state(id).fill =
                if matches!(color, Color::Inherit) { None } else { Some(*color) };
            redraw(backend, id, handle);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            backend.group_box_state(id).title_color =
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
        let state = backend.group_box_state(id);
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

pub(in crate::ports::android) fn redraw(backend: &mut AndroidBackend, id: EltId, handle: u64) {
    let state = backend.group_box_state(id).clone();
    let (w, h) = (state.width, state.height);
    if w <= 0 || h <= 0 {
        return;
    }
    let theme = backend.theme_snapshot().clone();
    let Some(host) = backend.host() else {
        return;
    };
    let title_a11y = state.title.trim().to_string();
    let mut canvas = Canvas::with_theme(w, h, theme.clone());
    let fill = state.fill.unwrap_or(theme.palette.surface);
    let border = theme.palette.border;
    let title_color = state.title_color.unwrap_or(theme.palette.muted_foreground);
    let radius = 6.min(w.min(h) / 2);
    canvas.set_fill(fill);
    canvas.fill_round_rect(0, 0, w, h, radius);
    canvas.set_color(border);
    canvas.set_stroke_width(1);
    canvas.draw_round_rect(0, 0, w, h, radius);
    if !state.title.is_empty() {
        canvas.set_font("sans-serif", 13, true, false, false);
        canvas.set_color(title_color);
        let metrics = canvas.font_metrics();
        let baseline = 4 + metrics.ascent;
        canvas.draw_text(8, baseline, &state.title);
    }
    let _ = host.post_ui(move |env, host| {
        if let Some(view) = host.view_ref(handle) {
            let _ = api::set_content_description(env, &view, &title_a11y);
        }
        Ok(())
    });
    match encode_commands(&canvas.commands) {
        Ok(data) => {
            if let Err(err) = host.set_canvas(handle, w, h, data) {
                support::log_error(&format!("group box setCanvas failed: {err}"));
            }
        }
        Err(err) => support::log_error(&format!("group box canvas rejected: {err}")),
    }
}
