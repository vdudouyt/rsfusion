//! Native `<TabBar>` built from Android `HorizontalScrollView`, `LinearLayout`,
//! `TextView` tabs and accent indicators, with all state and styling in Rust.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime, NativeEvent};
use super::super::jni_support::*;
use super::super::support;
use super::super::AndroidBackend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use jni::objects::{GlobalRef, JValue};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(in crate::ports::android) struct TabItem {
    pub item: GlobalRef,
    pub label: GlobalRef,
    pub indicator: GlobalRef,
    pub click_callback_id: u64,
    pub layout_callback_id: u64,
    pub focus_target_id: u64,
}

pub(in crate::ports::android) struct State {
    pub root: GlobalRef,
    pub row: GlobalRef,
    pub items: Vec<TabItem>,
    pub tabs: Vec<String>,
    pub selected_index: i32,
    pub requested_selection: i32,
    pub has_explicit_selection: bool,
    pub explicit_text_color: Option<i32>,
    pub enabled: bool,
    pub handle: u64,
}

fn resolve_displayed_selection(state: &mut State) {
    let count = state.tabs.len() as i32;
    if state.has_explicit_selection {
        if state.requested_selection < 0 {
            state.selected_index = -1;
        } else if state.requested_selection < count {
            state.selected_index = state.requested_selection;
        } else {
            state.selected_index = if count > 0 { 0 } else { -1 };
        }
    } else {
        state.selected_index = if count > 0 { 0 } else { -1 };
    }
}

pub(super) fn create(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    parent_handle: Option<u64>,
    window_handle: u64,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let density = host.density;
    let result = host.call_ui(move |env, host| {
        let root = api::new_view(env, "android/widget/HorizontalScrollView", host)?;
        api::call_void(env, &root, "android/widget/HorizontalScrollView", "setHorizontalScrollBarEnabled", "(Z)V", &[JValue::Bool(0)])?;
        api::call_void(env, &root, "android/widget/HorizontalScrollView", "setVerticalScrollBarEnabled", "(Z)V", &[JValue::Bool(0)])?;
        api::call_void(env, &root, "android/widget/HorizontalScrollView", "setFillViewport", "(Z)V", &[JValue::Bool(0)])?;
        api::call_void(env, &root, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(0)])?;
        let min_h = (48.0f32 * density).round().max(1.0) as i32;
        let min_w = (100.0f32 * density).round().max(1.0) as i32;
        api::set_minimum_size(env, &root, min_w, min_h)?;
        api::set_content_description(env, &root, "Tabs")?;
        api::call_void(env, &root, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &root, "android/view/View", "setFocusableInTouchMode", "(Z)V", &[JValue::Bool(1)])?;
        let focus = api::listener_focus(env, host, handle)?;
        api::call_void(
            env,
            &root,
            "android/view/View",
            "setOnFocusChangeListener",
            "(Landroid/view/View$OnFocusChangeListener;)V",
            &[JValue::Object(&focus)],
        )?;

        let row = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &row, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(0)])?;
        api::set_minimum_size(env, &row, 0, min_h)?;
        let center_v = api::gravity(env, "CENTER_VERTICAL");
        api::call_void(env, &row, "android/widget/LinearLayout", "setGravity", "(I)V", &[JValue::Int(center_v)])?;
        let row_params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-2), JValue::Int(-1)],
        )?;
        api::add_view(env, &root, &row, Some(&row_params))?;

        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let root_params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(III)V",
            &[JValue::Int(0), JValue::Int(0), JValue::Int(top_left)],
        )?;
        let target = if window_handle != 0 {
            host.view_ref(window_handle)
                .unwrap_or_else(|| host.content.clone())
        } else {
            host.content.clone()
        };
        api::add_view(env, &target, &root, Some(&root_params))?;
        let root_global = global_ref(env, &root)?;
        let row_global = global_ref(env, &row)?;
        Ok((root_global, row_global))
    });
    let Ok((root, row)) = result else {
        support::log_error(&format!("tab bar creation failed for handle {handle}"));
        return false;
    };
    host.ui_state
        .views
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            super::super::runtime::ViewEntry {
                view: root.clone(),
                parent: parent_handle,
                window: window_handle,
            },
        );
    backend.tab_bars.insert(
        id,
        State {
            root,
            row,
            items: Vec::new(),
            tabs: Vec::new(),
            selected_index: -1,
            requested_selection: -1,
            has_explicit_selection: false,
            explicit_text_color: None,
            enabled: true,
            handle,
        },
    );
    true
}

pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId) {
    let Some(state) = backend.tab_bars.remove(&id) else {
        return;
    };
    if let Some(host) = backend.host.as_ref() {
        for item in &state.items {
            host.unregister_callback(item.click_callback_id);
            host.unregister_callback(item.layout_callback_id);
        }
    }
}


pub(super) fn query(
    backend: &AndroidBackend,
    _id: EltId,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let host = backend.host()?;
    let density = backend.density();
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    let width = support::px_to_dp_ceil(width_px.max(0) as f64, density);
    let height = support::px_to_dp_ceil(height_px.max(0) as f64, density).max(48);
    Some(match what {
        QueryKind::SizeHint => (width.max(100), height),
        QueryKind::MinSizeHint => (40, height),
    })
}

pub(in crate::ports::android) fn set_enabled(backend: &mut AndroidBackend, id: EltId, enabled: bool) {
    if let Some(state) = backend.tab_bars.get_mut(&id) {
        state.enabled = enabled;
    }
    update_styles(backend, id);
}

pub(in crate::ports::android) fn user_select(
    backend: &mut AndroidBackend,
    id: EltId,
    index: usize,
) -> Option<usize> {
    let Some(state) = backend.tab_bars.get_mut(&id) else {
        return None;
    };
    if !state.enabled || index >= state.tabs.len() {
        return None;
    }
    state.requested_selection = index.min(i32::MAX as usize) as i32;
    state.has_explicit_selection = true;
    if state.selected_index == index as i32 {
        return None;
    }
    state.selected_index = index as i32;
    update_styles(backend, id);
    Some(index)
}

fn update_styles(backend: &mut AndroidBackend, id: EltId) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let theme = host.android_theme.clone();
    let Some(state) = backend.tab_bars.get(&id) else {
        return;
    };
    let selected = state.selected_index;
    let explicit = state.explicit_text_color;
    let enabled = state.enabled;
    let items: Vec<TabItem> = state.items.clone();
    let root = state.root.clone();
    let _ = host.post_ui(move |env, _host| {
        for (index, item) in items.iter().enumerate() {
            let is_selected = index as i32 == selected;
            let text_color = explicit.unwrap_or(if is_selected {
                theme.accent
            } else {
                theme.muted_foreground
            });
            api::set_text_color(env, &item.label, text_color)?;
            if let Ok(typeface) = get_static_field(
                env,
                "android/graphics/Typeface",
                "DEFAULT",
                "Landroid/graphics/Typeface;",
            )
            .and_then(ret_object)
            {
                api::call_void(
                    env,
                    &item.label,
                    "android/widget/TextView",
                    "setTypeface",
                    "(Landroid/graphics/Typeface;I)V",
                    &[
                        JValue::Object(&typeface),
                        JValue::Int(if is_selected { 1 } else { 0 }),
                    ],
                )?;
            }
            api::set_background_color(
                env,
                &item.indicator,
                if is_selected { theme.accent } else { 0 },
            )?;
            api::call_void(env, &item.item, "android/view/View", "setSelected", "(Z)V", &[JValue::Bool(is_selected as u8)])?;
            api::call_void(env, &item.item, "android/view/View", "setEnabled", "(Z)V", &[JValue::Bool(enabled as u8)])?;
            api::call_void(
                env,
                &item.item,
                "android/view/View",
                "setAlpha",
                "(F)V",
                &[JValue::Float(if enabled { 1.0 } else { 0.55 })],
            )?;
        }
        api::call_void(env, &root, "android/view/View", "requestLayout", "()V", &[])?;
        Ok(())
    });
}

fn scroll_item_into_view_ui(env: &mut jni::JNIEnv, root: &GlobalRef, item: &GlobalRef) {
    let layout_done = api::call_i32(env, item, "android/view/View", "getWidth", "()I", &[])
        .unwrap_or(0)
        > 0;
    if !layout_done {
        return;
    }
    let left = api::call_i32(env, item, "android/view/View", "getLeft", "()I", &[]).unwrap_or(0);
    let right = api::call_i32(env, item, "android/view/View", "getRight", "()I", &[]).unwrap_or(0);
    let viewport = api::call_i32(env, root, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
    let scroll_x = api::call_i32(env, root, "android/view/View", "getScrollX", "()I", &[]).unwrap_or(0);
    if left < scroll_x {
        let _ = api::call_void(
            env,
            root,
            "android/widget/HorizontalScrollView",
            "smoothScrollTo",
            "(II)V",
            &[JValue::Int(left), JValue::Int(0)],
        );
    } else if right > scroll_x + viewport {
        let _ = api::call_void(
            env,
            root,
            "android/widget/HorizontalScrollView",
            "smoothScrollTo",
            "(II)V",
            &[
                JValue::Int((right - viewport).max(0)),
                JValue::Int(0),
            ],
        );
    }
}

fn scroll_selected_into_view(backend: &mut AndroidBackend, id: EltId) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(state) = backend.tab_bars.get(&id) else {
        return;
    };
    let index = state.selected_index;
    if index < 0 || index as usize >= state.items.len() {
        return;
    }
    let item = state.items[index as usize].item.clone();
    let root = state.root.clone();
    let _ = host.post_ui(move |env, _host| {
        scroll_item_into_view_ui(env, &root, &item);
        Ok(())
    });
}

fn rebuild_items(backend: &mut AndroidBackend, id: EltId) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let theme = host.android_theme.clone();
    let density = host.density;
    let handle = match backend.tab_bars.get(&id) {
        Some(state) => state.handle,
        None => return,
    };
    let (tabs, row, root, old_items) = match backend.tab_bars.get(&id) {
        Some(state) => (
            state.tabs.clone(),
            state.row.clone(),
            state.root.clone(),
            state.items.clone(),
        ),
        None => return,
    };
    let item_height = (2.0f32 * density).round().max(1.0) as i32;
    let text_sp = theme.font_size_sp.max(14.0);
    struct BuiltItem {
        item: GlobalRef,
        label: GlobalRef,
        indicator: GlobalRef,
        click_callback_id: u64,
        layout_callback_id: u64,
        focus_target_id: u64,
    }
    let mut planned = Vec::new();
    for (index, text) in tabs.iter().enumerate() {
        let handle_click = handle;
        let focus_slot: Arc<Mutex<Option<GlobalRef>>> = Arc::new(Mutex::new(None));
        let click_focus = Arc::clone(&focus_slot);
        let click_callback_id = host.register_callback(move |env, host, _i, _l, _d, _t| {
            if let Ok(guard) = click_focus.lock() {
                if let Some(item) = guard.as_ref() {
                    let _ = api::call_bool(
                        env,
                        item,
                        "android/view/View",
                        "requestFocus",
                        "()Z",
                        &[],
                    );
                }
            }
            host.shared
                .push_event(NativeEvent::TabChanged(handle_click, index));
        });
        planned.push((index, text.clone(), click_callback_id, focus_slot));
    }
    let created_focus_ids: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
    let created_focus_ids_ui = Arc::clone(&created_focus_ids);
    let created_layout_callbacks: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
    let created_layout_callbacks_ui = Arc::clone(&created_layout_callbacks);
    let click_callback_ids: Vec<u64> = planned.iter().map(|(_, _, id, _)| *id).collect();
    let row_cleanup = row.clone();
    let result = host.call_ui(move |env, host| {
        api::call_void(env, &row, "android/view/ViewGroup", "removeAllViews", "()V", &[])?;
        let mut built = Vec::new();
        for (index, text, click_callback_id, focus_slot) in planned {
            let focus_ids = Arc::clone(&created_focus_ids_ui);
            let layout_callbacks = Arc::clone(&created_layout_callbacks_ui);
            let layout_root = root.clone();
            let row_item = row.clone();
            let built_item = local_frame(env, move |env| -> Result<BuiltItem, String> {
            let item = api::new_view(env, "android/widget/FrameLayout", host)?;
            let min_h = (48.0f32 * density).round().max(1.0) as i32;
            let min_w = (48.0f32 * density).round().max(1.0) as i32;
            let pad = (16.0f32 * density).round().max(1.0) as i32;
            api::set_minimum_size(env, &item, min_w, min_h)?;
            api::set_padding(env, &item, pad, 0, pad, 0)?;
            api::call_void(env, &item, "android/view/View", "setClickable", "(Z)V", &[JValue::Bool(1)])?;
            api::call_void(env, &item, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
            api::call_void(env, &item, "android/view/View", "setFocusableInTouchMode", "(Z)V", &[JValue::Bool(1)])?;
            let item_global = global_ref(env, &item)?;
            let focus_target_id =
                bridge::register_focus_view(host, handle, item_global.clone());
            if let Ok(mut ids) = focus_ids.lock() {
                ids.push(focus_target_id);
            }
            let focus = api::listener_focus(env, host, focus_target_id)?;
            api::call_void(
                env,
                &item,
                "android/view/View",
                "setOnFocusChangeListener",
                "(Landroid/view/View$OnFocusChangeListener;)V",
                &[JValue::Object(&focus)],
            )?;
            api::set_content_description(env, &item, &text)?;
            if let Some(resource_id) = resolve_selectable_background(env, host) {
                api::call_void(
                    env,
                    &item,
                    "android/view/View",
                    "setBackgroundResource",
                    "(I)V",
                    &[JValue::Int(resource_id)],
                )?;
            }
            let label = api::new_view(env, "android/widget/TextView", host)?;
            api::set_text(env, &label, &text)?;
            api::call_void(env, &label, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
            api::call_void(env, &label, "android/widget/TextView", "setIncludeFontPadding", "(Z)V", &[JValue::Bool(0)])?;
            let center = api::gravity(env, "CENTER");
            api::set_gravity(env, &label, "android/widget/TextView", center)?;
            api::call_void(
                env,
                &label,
                "android/widget/TextView",
                "setTextSize",
                "(IF)V",
                &[JValue::Int(2), JValue::Float(text_sp)],
            )?;
            let label_params = new_object(
                env,
                "android/widget/FrameLayout$LayoutParams",
                "(III)V",
                &[JValue::Int(-2), JValue::Int(-2), JValue::Int(center)],
            )?;
            api::add_view(env, &item, &label, Some(&label_params))?;
            let indicator = api::new_view(env, "android/view/View", host)?;
            api::set_background_color(env, &indicator, 0)?;
            let elevation = (1.0f32 * density).round().max(1.0);
            api::call_void(env, &indicator, "android/view/View", "setElevation", "(F)V", &[JValue::Float(elevation)])?;
            let bottom = api::gravity(env, "BOTTOM");
            let indicator_params = new_object(
                env,
                "android/widget/FrameLayout$LayoutParams",
                "(III)V",
                &[JValue::Int(-1), JValue::Int(item_height), JValue::Int(bottom)],
            )?;
            api::add_view(env, &item, &indicator, Some(&indicator_params))?;

            let click_listener = api::listener_ui_click(env, host, click_callback_id, 0)?;
            api::call_void(
                env,
                &item,
                "android/view/View",
                "setOnClickListener",
                "(Landroid/view/View$OnClickListener;)V",
                &[JValue::Object(&click_listener)],
            )?;

            let label_global = global_ref(env, &label)?;
            let indicator_global = global_ref(env, &indicator)?;
            if let Ok(mut slot) = focus_slot.lock() {
                *slot = Some(item_global.clone());
            }
            let layout_item = item_global.clone();
            let layout_indicator = indicator_global.clone();
            let layout_callback_id = host.register_callback(move |env, _host, _i, _l, _d, _t| {
                let inner_left = api::call_i32(env, &layout_item, "android/view/View", "getPaddingLeft", "()I", &[]).unwrap_or(0);
                let inner_right = api::call_i32(env, &layout_item, "android/view/View", "getWidth", "()I", &[])
                    .unwrap_or(0)
                    - api::call_i32(env, &layout_item, "android/view/View", "getPaddingRight", "()I", &[]).unwrap_or(0);
                let inner_width = (inner_right - inner_left).max(0);
                let height = api::call_i32(env, &layout_item, "android/view/View", "getHeight", "()I", &[]).unwrap_or(0);
                if inner_width <= 0 || height <= 0 {
                    return;
                }
                let pad_top = api::call_i32(env, &layout_item, "android/view/View", "getPaddingTop", "()I", &[]).unwrap_or(0);
                let pad_bottom = api::call_i32(env, &layout_item, "android/view/View", "getPaddingBottom", "()I", &[]).unwrap_or(0);
                let indicator_h = item_height;
                let top = pad_top.max(height - pad_bottom - indicator_h);
                let width_spec = api::android_measure_spec(inner_width, api::ANDROID_EXACTLY);
                let height_spec = api::android_measure_spec(indicator_h, api::ANDROID_EXACTLY);
                let _ = api::call_void(
                    env,
                    &layout_indicator,
                    "android/view/View",
                    "measure",
                    "(II)V",
                    &[JValue::Int(width_spec), JValue::Int(height_spec)],
                );
                let _ = api::call_void(
                    env,
                    &layout_indicator,
                    "android/view/View",
                    "layout",
                    "(IIII)V",
                    &[
                        JValue::Int(inner_left),
                        JValue::Int(top),
                        JValue::Int(inner_right),
                        JValue::Int(top + indicator_h),
                    ],
                );
                let selected = api::call_bool(env, &layout_item, "android/view/View", "isSelected", "()Z", &[])
                    .unwrap_or(false);
                if selected {
                    scroll_item_into_view_ui(env, &layout_root, &layout_item);
                }
            });
            if let Ok(mut ids) = layout_callbacks.lock() {
                ids.push(layout_callback_id);
            }
            if let Ok(listener) = api::listener_layout_change(env, host, layout_callback_id) {
                api::call_void(
                    env,
                    &item,
                    "android/view/View",
                    "addOnLayoutChangeListener",
                    "(Landroid/view/View$OnLayoutChangeListener;)V",
                    &[JValue::Object(&listener)],
                )?;
            }
            let lp = new_object(
                env,
                "android/widget/LinearLayout$LayoutParams",
                "(II)V",
                &[JValue::Int(-2), JValue::Int(-1)],
            )?;
            api::add_view(env, &row_item, &item, Some(&lp))?;
            let _ = (index, &click_callback_id);
            Ok(BuiltItem {
                item: item_global,
                label: label_global,
                indicator: indicator_global,
                click_callback_id,
                layout_callback_id,
                focus_target_id,
            })
            })?;
            built.push(built_item);
        }
        Ok(built)
    });
    let Ok(built) = result else {
        support::log_error("tab bar rebuild failed");
        if let Ok(ids) = created_focus_ids.lock() {
            for id in ids.iter().copied() {
                bridge::unregister_focus_target(&host, id);
            }
        }
        if let Ok(ids) = created_layout_callbacks.lock() {
            for id in ids.iter().copied() {
                host.unregister_callback(id);
            }
        }
        for id in &click_callback_ids {
            host.unregister_callback(*id);
        }
        for old in old_items {
            host.unregister_callback(old.click_callback_id);
            host.unregister_callback(old.layout_callback_id);
            bridge::unregister_focus_target(&host, old.focus_target_id);
        }
        if let Some(state) = backend.tab_bars.get_mut(&id) {
            state.items.clear();
        }
        let _ = host.call_ui(move |env, _host| {
            api::call_void(
                env,
                &row_cleanup,
                "android/view/ViewGroup",
                "removeAllViews",
                "()V",
                &[],
            )?;
            Ok(())
        });
        return;
    };
    for old in old_items {
        host.unregister_callback(old.click_callback_id);
        host.unregister_callback(old.layout_callback_id);
        bridge::unregister_focus_target(&host, old.focus_target_id);
    }
    let Some(state) = backend.tab_bars.get_mut(&id) else {
        return;
    };
    state.items = built
        .into_iter()
        .map(|b| TabItem {
            item: b.item,
            label: b.label,
            indicator: b.indicator,
            click_callback_id: b.click_callback_id,
            layout_callback_id: b.layout_callback_id,
            focus_target_id: b.focus_target_id,
        })
        .collect();
}

fn resolve_selectable_background(env: &mut jni::JNIEnv, host: &HostRuntime) -> Option<i32> {
    let attr = get_static_field(env, "android/R$attr", "selectableItemBackground", "I")
        .and_then(ret_int)
        .ok()?;
    let theme = api::call_obj(
        env,
        host.activity.as_obj(),
        "android/view/ContextThemeWrapper",
        "getTheme",
        "()Landroid/content/res/Resources$Theme;",
        &[],
    )
    .ok()?;
    let tv = new_object(env, "android/util/TypedValue", "()V", &[]).ok()?;
    let resolved = api::call_bool(
        env,
        &theme,
        "android/content/res/Resources$Theme",
        "resolveAttribute",
        "(ILandroid/util/TypedValue;Z)Z",
        &[JValue::Int(attr), JValue::Object(&tv), JValue::Bool(1)],
    )
    .ok()?;
    if !resolved {
        return None;
    }
    let resource_id = ret_int(get_field(env, &tv, "android/util/TypedValue", "resourceId", "I").ok()?).ok()?;
    (resource_id != 0).then_some(resource_id)
}

pub(in crate::ports::android) fn apply(
    backend: &mut AndroidBackend,
    id: EltId,
    _handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Tabs, PropValue::Options(tabs)) => {
            let Some(state) = backend.tab_bars.get_mut(&id) else {
                return false;
            };
            state.tabs = tabs.clone();
            resolve_displayed_selection(state);
            rebuild_items(backend, id);
            update_styles(backend, id);
            scroll_selected_into_view(backend, id);
            true
        }
        (PropKind::SelectedIndex, PropValue::Int(index)) => {
            let Some(state) = backend.tab_bars.get_mut(&id) else {
                return false;
            };
            state.has_explicit_selection = true;
            state.requested_selection = (*index).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            resolve_displayed_selection(state);
            update_styles(backend, id);
            scroll_selected_into_view(backend, id);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            let argb = api::argb_rgb(r, g, b);
            let Some(state) = backend.tab_bars.get_mut(&id) else {
                return false;
            };
            state.explicit_text_color = if inherit { None } else { Some(argb) };
            update_styles(backend, id);
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            let Some(host) = backend.host.clone() else {
                return false;
            };
            let (r, g, b, inherit) = support::split_color(*color);
            let argb = api::argb_rgb(r, g, b);
            let Some(state) = backend.tab_bars.get(&id) else {
                return false;
            };
            let root = state.root.clone();
            let _ = host.post_ui(move |env, _host| {
                if inherit {
                    api::set_background_drawable(env, &root, None)?;
                } else {
                    api::set_background_color(env, &root, argb)?;
                }
                Ok(())
            });
            true
        }
        _ => false,
    }
}
