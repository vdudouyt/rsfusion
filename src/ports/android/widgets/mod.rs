//! Native Android widget dispatch and measurement helpers.
//!
//! All widget state and Android framework calls live in Rust. Each widget is a
//! native Android View hosted under the window content FrameLayout; Java only
//! provides the generic canvas view and listener/task trampoline.

pub(super) mod grid;
pub(super) mod grid_canvas;
pub(super) mod grid_core;
pub(super) mod group_box;
pub(super) mod native;
pub(super) mod scroll_bar;
pub(super) mod self_drawn;
pub(super) mod splitter;
pub(super) mod state;
pub(super) mod table;
pub(super) mod tabs;
pub(super) mod toolbar;
pub(super) mod tree;
pub(super) mod window;

use super::android_api as api;
use super::bridge::{self, HostRuntime};
use super::jni_support::*;
use super::support::{self, guard_if, guard_some, if_some, when};
use super::AndroidBackend;
use crate::tree::{EltId, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind};
use jni::objects::{JObject, JValue};

pub(super) fn create_canvas_view(backend: &mut AndroidBackend, handle: u64, parent_handle: Option<u64>,
    window_handle: u64, description: &str, self_drawn_input: bool, focusable: bool,
    transparent_background: bool) -> bool {
    guard_some!(host = backend.host.clone());
    let description = description.to_string();
    let theme = host.android_theme.clone();
    let density = host.density;
    let result = host.call_ui(move |env, host| {
                let description_obj: JObject = jobj_string(env, &description)?;
        let view = jnew!(env, "dev/rsfusion/android/host/NativeCanvasView",
            "(Landroid/content/Context;Ldev/rsfusion/android/host/AndroidHost;JLjava/lang/String;ZZ)V", &[JValue::Object(host.activity.as_obj()), JValue::Object(host.ui.as_obj()), JValue::Long(handle as i64), JValue::Object(&description_obj), JValue::Bool(if self_drawn_input {1 } else {0 }), JValue::Bool(if focusable {1 } else {0 }), ])?;
        let configure = jcall!(env, &view, "dev/rsfusion/android/host/NativeCanvasView",
            "configure", "(FFFII)V", &[JValue::Float(density), JValue::Float(theme.scaled_density), JValue::Float(theme.font_size_sp), JValue::Int(if transparent_background {0 } else {theme.background }), JValue::Int(theme.foreground), ])?;
        ret_void(configure)?;
        if !self_drawn_input && !focusable {
            let touch_flag = jcall!(env, &view, "dev/rsfusion/android/host/NativeCanvasView",
                "setTouchable", "(Z)V", &[JValue::Bool(0)])?;
            ret_void(touch_flag)?;
        }
        if transparent_background {
            let draw_bg = jcall!(env, &view, "dev/rsfusion/android/host/NativeCanvasView",
                "setDrawBackground", "(Z)V", &[JValue::Bool(0)])?;
            ret_void(draw_bg)?;
        }
        let target = if window_handle != 0 {
            host.view_ref(window_handle).unwrap_or_else(|| host.content.clone())
        } else {
            host.content.clone()
        };
        api::add_frame_origin(env, &target, &view)?;
        let global = global_ref(env, &view)?;
        Ok(global)
    });
    let Ok(view) = result else {
        support::log_error(&format!("canvas view creation failed for handle {handle}"));
        return false;
    };
    support::lock_or_recover!(host.ui_state.views).insert(handle, super::runtime::ViewEntry {
                view, parent: parent_handle, window: window_handle,
            });
    true
}

pub(super) fn destroy_canvas_view(backend: &mut AndroidBackend, handle: u64) {
    guard_some!(host = backend.host.clone());
    if let Some(view) = host.view_ref(handle) {
        let _ = host.post_ui(move |env, _host| {
            let _ = jcall!(env, &view, "dev/rsfusion/android/host/NativeCanvasView", "destroy", "()V", &[]);
            Ok(())
        });
    }
}

pub(super) fn create(backend: &mut AndroidBackend, id: EltId, kind: WidgetKind, handle: u64, parent: Option<EltId>,
    window_id: EltId) -> bool {
    if backend.host.is_none() {
        support::log_error(&format!("create {kind:?} (handle {handle}) skipped: Android host runtime is not bound"));
        return false;
    }
    let parent_handle = parent.and_then(|id| backend.id_to_handle.get(&id).copied());
    let window_handle = backend.id_to_handle.get(&window_id).copied().unwrap_or(0);
    let created = match kind {
        WidgetKind::Window => window::create(backend, id, handle),
        WidgetKind::ScrollBar => scroll_bar::create(backend, id, handle, parent_handle),
        WidgetKind::GroupBox => group_box::create(backend, id, handle, parent_handle),
        WidgetKind::SelfDrawn => self_drawn::create(backend, id, handle, parent_handle),
        WidgetKind::Table => table::create(backend, id, handle, parent_handle),
        WidgetKind::Tree => tree::create(backend, id, handle, parent_handle),
        WidgetKind::TabBar => tabs::create(backend, id, handle, parent_handle, window_handle),
        WidgetKind::Splitter => splitter::create(backend, id, handle, parent_handle, window_handle), _ => {
            let code = support::kind_code(kind);
            native::create(backend, id, handle, code, parent_handle, window_handle)
        }
    };
    guard_if!(!created, false);
    guard_if!(kind == WidgetKind::Window, true);
    if let Some(parent_id) = parent {
        match backend.kinds.get(&parent_id).copied() {
            Some(WidgetKind::Table) => {
                if matches!(kind, WidgetKind::Container | WidgetKind::Splitter) {
                    support::log_warn(&format!(
                        "Unsupported logical container widget in <Table> <Cell> (handle {handle}); use a leaf/composite native control"
                    ));
                    if let Some(host) = backend.host() {
                        if let Some(view) = host.view_ref(handle) {
                            let _ = host.post_ui(move |env, _host| {
                                let _ = api::set_visibility(env, &view, api::VIEW_GONE);
                                Ok(())
                            });
                        }
                    }
                } else {
                    table::adopt_cell_child(backend, parent_id, id, handle);
                }
            }
            Some(WidgetKind::Splitter) => {
                splitter::adopt_pane(backend, parent_id, id, handle);
            }
            _ => {
                if table::is_cell_descendant(backend, parent_id) {
                    support::log_warn(&format!(
                        "Unsupported logical widget inside a <Table> <Cell> (handle {handle}); <Cell> must contain one leaf or native composite control"
                    ));
                    if let Some(host) = backend.host() {
                        if let Some(view) = host.view_ref(handle) {
                            let _ = host.post_ui(move |env, _host| {
                                let _ = api::set_visibility(env, &view, api::VIEW_GONE);
                                Ok(())
                            });
                        }
                    }
                } else if let Some((splitter_id, pane_id)) = splitter::pane_context(backend, parent_id)
                {
                    splitter::adopt_pane_child(backend, splitter_id, pane_id, id, handle);
                }
            }
        }
    }
    true
}

fn apply_geometry(backend: &mut AndroidBackend, id: EltId, kind: WidgetKind, handle: u64, rect: crate::types::Rect,
) -> bool {
    guard_some!(host = backend.host.clone());
    // Table cell children and splitter pane children have specialized geometry
    // handled by their host modules.
    if matches!(kind, WidgetKind::Table | WidgetKind::Tree | WidgetKind::Splitter) {
        let handled = match kind {
            WidgetKind::Table => table::apply_geometry(backend, id, handle, rect),
            WidgetKind::Tree => tree::apply_geometry(backend, id, handle, rect),
            WidgetKind::Splitter => splitter::apply_geometry(backend, id, handle, rect), _ => false,
        };
        guard_if!(handled, true);
    }
    guard_if!(splitter::is_pane_descendant(backend, id), splitter::apply_child_geometry(backend, id, handle, rect));
    guard_if!(table::is_cell_descendant(backend, id), true);
    let density = backend.density();
    let (x, y, width, height) = support::rect_to_px(rect, density);
    let _ = host.post_ui(move |env, host| {
        if let Some(view) = host.view_ref(handle) {
            api::set_geometry_in_parent(env, &view, x, y, width.max(0), height.max(0))?;
            if bridge::focus_within(host, handle) || bridge::has_pending_focus(host, handle)
                || bridge::pending_focus_within(host, handle)
            {
                host.request_focus_check(env);
            }
        }
        Ok(())
    });
    true
}

fn set_tooltip_recursive(env: &mut jni::JNIEnv, host: &HostRuntime, view: &jni::objects::JObject<'_>, text: &str,
    sdk: i32, long_click: Option<&jni::objects::JObject<'_>>) -> Result<(), String> {
    if sdk >= 26 {
        if text.is_empty() {
            api::j_void!(env, view, "android/view/View", "setTooltipText", "(Ljava/lang/CharSequence;)V",
                &[JValue::Object(&JObject::null())])?;
        } else {
                        let obj: JObject = jobj_string(env, text)?;
            api::j_void!(env, view, "android/view/View", "setTooltipText", "(Ljava/lang/CharSequence;)V",
                &[JValue::Object(&obj)])?;
        }
    } else if text.is_empty() {
        api::j_void!(env, view, "android/view/View", "setOnLongClickListener", "(Landroid/view/View$OnLongClickListener;)V",
            &[JValue::Object(&JObject::null())])?;
    } else if let Some(listener) = long_click {
        api::j_void!(env, view, "android/view/View", "setOnLongClickListener", "(Landroid/view/View$OnLongClickListener;)V",
            &[JValue::Object(listener)])?;
    }
    if class_is(env, view, "android/view/ViewGroup") {
        let count = api::j_i32!(env, view, "android/view/ViewGroup", "getChildCount", "()I", &[])?;
        for index in 0..count {
            local_frame(env, |env| -> Result<(), String> {
                let child = api::j_obj!(env, view, "android/view/ViewGroup", "getChildAt", "(I)Landroid/view/View;",
                    &[JValue::Int(index)])?;
                when!(!child.is_null(), set_tooltip_recursive(env, host, &child, text, sdk, long_click)?;);
                Ok(())
            })?;
        }
    }
    Ok(())
}

fn apply_tooltip_with(backend: &mut AndroidBackend, handle: u64, text: &str) -> bool {
    guard_some!(host = backend.host.clone());
    let text = text.to_string();
    let _ = host.post_ui(move |env, host| {
        let old_callback = support::lock_or_recover!(host.ui_state.tooltip_callbacks).remove(&handle);
        if_some!(callback_id = old_callback, host.unregister_callback(callback_id););
        if let Some(view) = host.view_ref(handle) {
            let sdk = api::sdk_int(env);
            let long_click = if sdk < 26 && !text.is_empty() {
                let toast_text = text.clone();
                let callback_id = host.register_callback(move |env, host, _i, _l, _d, _t| {
                        if let Ok(value) = jstring(env, &toast_text) {
                            let obj: JObject = value.into();
                            if let Ok(toast) = jcall_static!(env, "android/widget/Toast",
                                "makeText", "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;", &[JValue::Object(host.activity.as_obj()), JValue::Object(&obj), JValue::Int(0), ])
                            .and_then(ret_object)
                            {
                                let _ = api::j_void!(env, &toast, "android/widget/Toast", "show", "()V", &[]);
                            }
                        }
                    });
                match api::listener_ui_long_click(env, host, callback_id) {
                    Ok(listener) => {
                        support::lock_or_recover!(host.ui_state.tooltip_callbacks).insert(handle, callback_id);
                        Some(listener)
                    }
                    Err(_) => {
                        host.unregister_callback(callback_id);
                        None
                    }
                }
            } else {
                None
            };
            set_tooltip_recursive(env, host, view.as_obj(), &text, sdk, long_click.as_ref())?;
        }
        Ok(())
    });
    true
}

fn apply_focus(backend: &mut AndroidBackend, _id: EltId, handle: u64, focused: bool) -> bool {
    guard_some!(host = backend.host.clone());
    if focused {
        bridge::request_widget_focus(&host, handle);
    } else {
        bridge::clear_widget_focus(&host, handle);
    }
    true
}

pub(super) fn update_child_logical_size(backend: &mut AndroidBackend, child_id: EltId, pixel_width: i32,
    pixel_height: i32, density: f32) {
    let width = support::px_to_dp_ceil(pixel_width.max(0) as f64, density);
    let height = support::px_to_dp_ceil(pixel_height.max(0) as f64, density);
    match backend.kinds.get(&child_id).copied() {
        Some(WidgetKind::ScrollBar) => {
            scroll_bar::set_logical_size(backend, child_id, width, height);
        }
        Some(WidgetKind::GroupBox) => {
            group_box::set_logical_size(backend, child_id, width, height);
        }
        _ => {}
    }
}

pub(super) fn resize_embedded(backend: &mut AndroidBackend, id: EltId, width: i32, height: i32) {
    let (width, height) = (width.max(0), height.max(0));
    match backend.kinds.get(&id).copied() {
        Some(WidgetKind::Table) => {
            let changed = backend.tables.get_mut(&id).map(|state| {
                let changed = state.core.base.width != width || state.core.base.height != height;
                state.core.base.width = width;
                state.core.base.height = height;
                changed
            }).unwrap_or(false);
            when!(changed, table::resize(backend, id););
        }
        Some(WidgetKind::Tree) => {
            let changed = backend.trees.get_mut(&id).map(|state| {
                let changed = state.core.base.width != width || state.core.base.height != height;
                state.core.base.width = width;
                state.core.base.height = height;
                changed
            }).unwrap_or(false);
            when!(changed, tree::resize(backend, id););
        }
        Some(WidgetKind::Splitter) => {
            let changed = backend.splitters.get_mut(&id).map(|state| {
                let changed = state.width_px != width || state.height_px != height;
                state.width_px = width;
                state.height_px = height;
                changed
            }).unwrap_or(false);
            when!(changed, splitter::reapply(backend, id););
        }
        _ => {}
    }
}

pub(super) fn apply(backend: &mut AndroidBackend, id: EltId, handle: u64, kind: WidgetKind, prop: PropKind,
    value: &PropValue) -> bool {
    guard_if!(kind == WidgetKind::Window, window::apply(backend, id, handle, prop, value));
    // Custom modules own their geometry/color/state props when they handle them.
    let custom_handled = match kind {
        WidgetKind::ScrollBar => scroll_bar::apply(backend, id, handle, prop, value),
        WidgetKind::GroupBox => group_box::apply(backend, id, handle, prop, value),
        WidgetKind::SelfDrawn => self_drawn::apply(backend, id, handle, prop, value),
        WidgetKind::Table => table::apply(backend, id, handle, prop, value),
        WidgetKind::Tree => tree::apply(backend, id, handle, prop, value),
        WidgetKind::TabBar => tabs::apply(backend, id, handle, prop, value),
        WidgetKind::Splitter => splitter::apply(backend, id, handle, prop, value), _ => false,
    };
    guard_if!(custom_handled, true);
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            return apply_geometry(backend, id, kind, handle, *rect);
        }
        (PropKind::Tooltip, PropValue::Text(text)) => {
            return apply_tooltip_with(backend, handle, text);
        }
        (PropKind::Focus, PropValue::Bool(focused)) => {
            return apply_focus(backend, id, handle, *focused);
        }
        _ => {}
    }
    if matches!(kind, WidgetKind::Window | WidgetKind::GroupBox | WidgetKind::ScrollBar | WidgetKind::SelfDrawn
            | WidgetKind::Table| WidgetKind::Tree| WidgetKind::TabBar| WidgetKind::Splitter) {
        return false;
    }
    let code = support::kind_code(kind);
    native::apply(backend, id, handle, code, prop, value)
}

fn measured_query_mode(host: &HostRuntime, density: f32, handle: u64, what: QueryKind, slack: i32, size_min: i32,
    min_hint: i32, min_height: i32, require_positive: bool, fixed_min: bool) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    guard_if!(require_positive && (width_px <= 0 || height_px <= 0), None);
    let width = support::px_to_dp_ceil(width_px.max(0) as f64, density).saturating_add(slack);
    let height = support::px_to_dp_ceil(height_px.max(0) as f64, density).max(min_height);
    Some(match what {
        QueryKind::SizeHint => (width.max(size_min), height), QueryKind::MinSizeHint if fixed_min => (min_hint, height),
        QueryKind::MinSizeHint => (width.min(min_hint), height),
    })
}



fn fixed_query(what: QueryKind, size: (i32, i32), min: (i32, i32)) -> Option<(i32, i32)> {
    Some(match what { QueryKind::SizeHint => size, QueryKind::MinSizeHint => min, })
}

fn query_image(backend: &AndroidBackend, id: EltId, handle: u64, what: QueryKind) -> Option<(i32, i32)> {
    let state = backend.widget_states.get(&id)?;
    let source = state.image_source.clone();
    let icon_size = state.icon_size_dp;
    if !state.image_bytes.is_empty() {
        guard_if!(icon_size > 0, Some((icon_size, icon_size)));
        guard_if!(let Some((width, height)) = support::png_pixels(&state.image_bytes), Some((width.max(1).min(i32::MAX as u32) as i32, height.max(1).min(i32::MAX as u32) as i32)));
        if let Some(host) = backend.host() {
            if let Ok((width_px, height_px)) = host.measure_view_px(handle, what as i32) {
                if width_px > 0 && height_px > 0 {
                    return Some((support::px_to_dp_ceil(width_px as f64, backend.density()),
                        support::px_to_dp_ceil(height_px as f64, backend.density())));
                }
            }
        }
    }
    guard_if!(source.is_empty(), None);
    let font = backend.ui_font();
    let (width, height) = super::android_measure_text(&font, &source);
    (width > 0 && height > 0).then_some((width, height))
}

pub(super) fn query(backend: &AndroidBackend, id: EltId, kind: WidgetKind, handle: u64, what: QueryKind,
) -> Option<(i32, i32)> {
    let host = backend.host()?;
    let density = backend.density();
    let measured = |slack, size_min, min_hint, min_height, positive, fixed_min| {
        measured_query_mode(&host, density, handle, what, slack, size_min, min_hint, min_height, positive, fixed_min)
    };
    match kind {
        WidgetKind::Button => measured(2, 0, 44, 0, true, false),
        WidgetKind::Text => measured(1, 0, 80, 0, true, false),
        WidgetKind::Hyperlink => measured(2, 0, 80, 0, true, false),
        WidgetKind::TextField => measured(0, 150, 50, 24, false, true),
        WidgetKind::TextArea | WidgetKind::RichTextArea => fixed_query(what, (240, 100), (120, 48)),
        WidgetKind::CheckBox => measured(1, 80, 80, 48, true, false),
        WidgetKind::RadioButton => measured(2, 80, 80, 48, true, false),
        WidgetKind::ComboBox => measured(0, 120, 80, 48, false, true),
        WidgetKind::ListBox => fixed_query(what, (200, 150), (80, 60)),
        WidgetKind::ProgressBar => fixed_query(what, (100, 20), (40, 20)),
        WidgetKind::Slider => fixed_query(what, (150, 48), (40, 48)),
        WidgetKind::SpinBox | WidgetKind::DoubleSpinBox => fixed_query(what, (180, 48), (150, 48)),
        WidgetKind::DatePicker | WidgetKind::TimePicker => measured(0, 150, 50, 48, false, true),
        WidgetKind::Image => query_image(backend, id, handle, what),
        WidgetKind::ScrollBar => scroll_bar::query(backend, id, what),
        WidgetKind::TabBar => tabs::query(backend, id, handle, what), WidgetKind::Splitter => splitter::query(what),
        WidgetKind::SelfDrawn => self_drawn::query(what), WidgetKind::Table => table::query(what),
        WidgetKind::Tree => tree::query(what), _ => None,
    }
}

pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId, kind: WidgetKind) {
    if let Some(handle) = backend.id_to_handle.get(&id).copied() {
        if let Some(host) = backend.host.as_ref() {
            let callback = support::lock_or_recover!(host.ui_state.tooltip_callbacks).remove(&handle);
            if_some!(callback_id = callback, host.unregister_callback(callback_id););
        }
    }
    if kind != WidgetKind::Window {
        splitter::remove_child(backend, id);
        table::remove_cell_child(backend, id);
    }
    match kind {
        WidgetKind::Window => {
            if_some!(handle = backend.id_to_handle.get(&id).copied(), window::destroy(backend, id, handle););
        }
        WidgetKind::ScrollBar => scroll_bar::destroy(backend, id),
        WidgetKind::GroupBox => group_box::destroy(backend, id),
        WidgetKind::SelfDrawn => self_drawn::destroy(backend, id), WidgetKind::Table => table::destroy(backend, id),
        WidgetKind::Tree => tree::destroy(backend, id), WidgetKind::TabBar => tabs::destroy(backend, id),
        WidgetKind::Splitter => splitter::destroy(backend, id), _ => native::destroy(backend, id),
    }
}
