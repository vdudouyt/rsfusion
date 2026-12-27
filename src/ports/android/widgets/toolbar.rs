//! Native Android `android.widget.Toolbar` chrome implemented in Rust.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime, NativeEvent};
use super::super::jni_support::*;
use super::super::support::{self, guard_if, if_ok, if_some, when};
use super::super::runtime::{ToolbarSlot, ToolbarUiState};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;
use std::sync::{Arc, Mutex};

fn dp(density: f32, value: f32) -> i32 { (value * density).round().max(1.0) as i32 }

#[derive(Default)]
pub(in crate::ports::android) struct ToolbarItemSpec {
    pub separator: bool,
    pub label: String,
    pub action: String,
    pub tooltip: String,
    pub enabled: bool,
    pub checked: bool,
    pub has_checked: bool,
    pub icon: Option<&'static [u8]>,
}

fn show_tooltip_toast(env: &mut JNIEnv, host: &HostRuntime, text: &str) {
    if let Ok(value) = jstring(env, text) {
        let obj: JObject = value.into();
        if let Ok(toast) = jcall_static!(env, "android/widget/Toast",
            "makeText", "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;", &[JValue::Object(host.activity.as_obj()), JValue::Object(&obj), JValue::Int(0), ])
        .and_then(ret_object)
        {
            let _ = api::j_void!(env, &toast, "android/widget/Toast", "show", "()V", &[]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ports::android) fn install(host: &std::sync::Arc<HostRuntime>, root_handle: u64, label: &str,
    bottom: bool, items: Vec<ToolbarItemSpec>) -> Result<(), String> {
    // Remove any previous toolbar synchronously first so callback ids/views are
    // cleaned up before installing the new strip.
    remove_sync(host)?;
    guard_if!(items.is_empty(), Ok(()));
    let label = label.to_string();
    struct SlotPlan {
        separator: bool, label: String, action: String, tooltip: String, enabled: bool, checked: bool,
        has_checked: bool, icon: Option<Vec<u8>>, callback_id: u64, tooltip_callback_id: u64,
    }
    let last_non_separator = items.iter().rposition(|item| !item.separator).unwrap_or(0);
    let mut plans: Vec<SlotPlan> = Vec::new();
    let mut seen_item = false;
    let mut last_was_separator = false;
    for (index, item) in items.into_iter().enumerate() {
        if item.separator {
            when!(!seen_item || index >= last_non_separator || last_was_separator, continue;);
            plans.push(SlotPlan {
                separator: true, label: String::new(), action: String::new(), tooltip: String::new(),
                enabled: false, checked: false, has_checked: false, icon: None, callback_id: 0, tooltip_callback_id: 0,
            });
            last_was_separator = true;
            continue;
        }
        seen_item = true;
        last_was_separator = false;
        let mut display = item.label;
        if display.is_empty() {
            display = if !item.action.is_empty() { item.action.clone() }
                else if !item.tooltip.is_empty() { item.tooltip.clone() }
                else { "Item".to_string() };
        }
        let callback_id = if item.enabled && !item.action.is_empty() {
            let action_clone = item.action.clone();
            host.register_callback(move |_env, host, _i, _l, _d, _t| {
                host.shared.push_event(NativeEvent::ShortcutTriggered(root_handle, true, action_clone.clone()));
            })
        } else { 0 };
        let tooltip_callback_id = if !item.tooltip.is_empty() {
            let tip = item.tooltip.clone();
            host.register_callback(move |env, host, _i, _l, _d, _t| show_tooltip_toast(env, host, &tip))
        } else { 0 };
        plans.push(SlotPlan {
            separator: false, label: display, action: item.action, tooltip: item.tooltip,
            enabled: item.enabled, checked: item.checked, has_checked: item.has_checked,
            icon: item.icon.map(|bytes| bytes.to_vec()), callback_id, tooltip_callback_id,
        });
    }
    guard_if!(plans.is_empty(), Ok(()));
    let layout_cb = host.register_callback(|env, host, _i, _l, _d, _t| on_toolbar_layout(env, host));
    let overflow_cb = host.register_callback(|env, host, _i, _l, _d, _t| show_overflow_menu(env, host));
    let slot_callback_ids: Vec<u64> = plans.iter().flat_map(|p| [p.callback_id, p.tooltip_callback_id])
        .filter(|id| *id != 0).collect();
    let created_focus_ids: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
    let created_focus_ids_ui = Arc::clone(&created_focus_ids);

    let result = host.call_ui(move |env, host| {
        let density = host.density;
        let theme = host.android_theme.clone();
        let mut slots: Vec<ToolbarSlot> = Vec::new();
        for plan in plans {
            let slot = local_frame(env, |env| -> Result<ToolbarSlot, String> {
            if plan.separator {
                let divider = api::new_view(env, "android/view/View", host)?;
                api::set_background_color(env, &divider, theme.border)?;
                return Ok(ToolbarSlot {
                    view: global_ref(env, &divider)?, separator: true, label: String::new(), action: String::new(),
                    tooltip: String::new(), enabled: false, checked: false, has_checked: false, bitmap: None,
                    width_px: 0, focus_target_id: 0,
                });
            }
            let bitmap = if let Some(icon) = &plan.icon {
                let mut bitmap = api::decode_bitmap(env, icon)?;
                if let Some(bmp) = bitmap.as_ref() {
                    let (width, height) = api::bitmap_size(env, bmp);
                    if width > 0 && height > 0 {
                        let max_px = dp(density, 24.0).max(1);
                        let scale = (max_px as f64 / width as f64).min(max_px as f64 / height as f64);
                        let scaled_w = ((width as f64 * scale).round() as i32).max(1);
                        let scaled_h = ((height as f64 * scale).round() as i32).max(1);
                        if scaled_w != width || scaled_h != height {
                            if let Ok(scaled) = api::scale_bitmap(env, bmp, scaled_w, scaled_h)
                            {
                                if !env.is_same_object(bmp, &scaled).unwrap_or(false) {
                                    api::recycle_bitmap(env, bmp);
                                    bitmap = Some(scaled);
                                }
                            }
                        }
                    }
                }
                bitmap
            } else {
                None
            };
            let item = api::new_view(env, "android/widget/TextView", host)?;
            let item_global = global_ref(env, &item)?;
            let focus_target_id = if plan.enabled {
                let id = bridge::register_focus_view(host, root_handle, item_global.clone());
                if_ok!(mut ids = created_focus_ids_ui.lock(), ids.push(id););
                id
            } else {
                0
            };
            api::set_text(env, &item, &plan.label)?;
            api::j_void!(env, &item, "android/widget/TextView", "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
            if let Ok(ellipsize) = jget_static!(env, "android/text/TextUtils$TruncateAt",
                "END", "Landroid/text/TextUtils$TruncateAt;").and_then(ret_object)
            {
                let _ = api::j_void!(env, &item, "android/widget/TextView", "setEllipsize", "(Landroid/text/TextUtils$TruncateAt;)V",
                    &[JValue::Object(&ellipsize)]);
            }
            let _ = api::j_void!(env, &item, "android/widget/TextView", "setMaxWidth", "(I)V",
                &[JValue::Int(dp(density, 220.0))]);
            let center = api::gravity(env, "CENTER");
            api::set_gravity(env, &item, "android/widget/TextView", center)?;
            api::set_text_color(env, &item, theme.foreground)?;
            api::j_void!(env, &item, "android/widget/TextView", "setTextSize", "(IF)V",
                &[JValue::Int(0), JValue::Float(theme.resolved_text_size_px(15.0))])?;
            api::set_minimum_size(env, &item, dp(density, 48.0), dp(density, 48.0))?;
            api::set_padding(env, &item, dp(density, 12.0), 0, dp(density, 12.0), 0)?;
            if let Some(bitmap) = &bitmap {
                let resources = api::j_obj!(env, host.activity.as_obj(), "android/content/ContextWrapper", "getResources", "()Landroid/content/res/Resources;",
                    &[])?;
                let bd = jnew!(env, "android/graphics/drawable/BitmapDrawable",
                    "(Landroid/content/res/Resources;Landroid/graphics/Bitmap;)V", &[JValue::Object(&resources), JValue::Object(bitmap)])?;
                let null = JObject::null();
                api::j_void!(env, &item, "android/widget/TextView", "setCompoundDrawablesRelativeWithIntrinsicBounds", "(Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;Landroid/graphics/drawable/Drawable;)V",
                    &[JValue::Object(&bd), JValue::Object(&null), JValue::Object(&null), JValue::Object(&null)])?;
                api::j_void!(env, &item, "android/widget/TextView", "setCompoundDrawablePadding", "(I)V",
                    &[JValue::Int(dp(density, 6.0))])?;
            }
            let bg = item_background(env, host, plan.checked)?;
            if_some!(bg = bg, api::set_background_drawable(env, &item, Some(&bg))?;);
            let mut description = plan.label.clone();
            when!(plan.has_checked, description.push_str(if plan.checked { ", checked" } else { ", unchecked" }););
            if !plan.tooltip.is_empty() {
                description.push_str(", ");
                description.push_str(&plan.tooltip);
            }
            api::set_content_description(env, &item, &description)?;
            if !plan.tooltip.is_empty() {
                if api::sdk_int(env) >= 26 {
                                        let obj: JObject = jobj_string(env, &plan.tooltip)?;
                    let _ = api::j_void!(env, &item, "android/view/View", "setTooltipText", "(Ljava/lang/CharSequence;)V",
                        &[JValue::Object(&obj)]);
                } else if plan.tooltip_callback_id != 0 {
                    if let Ok(listener) = api::listener_ui_long_click(env, host, plan.tooltip_callback_id)
                    {
                        let _ = api::j_void!(env, &item, "android/view/View", "setOnLongClickListener", "(Landroid/view/View$OnLongClickListener;)V",
                            &[JValue::Object(&listener)]);
                    }
                }
            }
            api::j_void!(env, &item, "android/view/View", "setEnabled", "(Z)V", &[JValue::Bool(bool_arg(plan.enabled))])?;
            api::j_void!(env, &item, "android/view/View", "setClickable", "(Z)V",
                &[JValue::Bool(bool_arg(plan.enabled))])?;
            api::j_void!(env, &item, "android/view/View", "setFocusable", "(Z)V",
                &[JValue::Bool(bool_arg(plan.enabled))])?;
            if focus_target_id != 0 {
                if let Ok(focus) = api::listener_focus(env, host, focus_target_id) {
                    let _ = api::j_void!(env, &item, "android/view/View", "setOnFocusChangeListener", "(Landroid/view/View$OnFocusChangeListener;)V",
                        &[JValue::Object(&focus)]);
                }
            }
            if !plan.enabled {
                api::j_void!(env, &item, "android/view/View", "setAlpha", "(F)V", &[JValue::Float(0.45)])?;
            } else if plan.callback_id != 0 {
                let listener = api::listener_ui_click(env, host, plan.callback_id, 0)?;
                api::j_void!(env, &item, "android/view/View", "setOnClickListener", "(Landroid/view/View$OnClickListener;)V",
                    &[JValue::Object(&listener)])?;
            }
            let bitmap_global = match &bitmap {
                Some(bitmap) => Some(global_ref(env, bitmap)?), None => None,
            };
            Ok(ToolbarSlot {
                view: item_global, separator: false, label: plan.label, action: plan.action, tooltip: plan.tooltip,
                enabled: plan.enabled, checked: plan.checked, has_checked: plan.has_checked, bitmap: bitmap_global,
                width_px: 0, focus_target_id,
            })
            })?;
            slots.push(slot);
        }
        guard_if!(slots.is_empty(), Ok(None));
        let height_px = dp(density, 56.0);
        let toolbar = api::new_view(env, "android/widget/Toolbar", host)?;
        api::j_void!(env, &toolbar, "android/widget/Toolbar", "setContentInsetsAbsolute", "(II)V",
            &[JValue::Int(0), JValue::Int(0)])?;
        api::set_padding(env, &toolbar, 0, 0, 0, 0)?;
        api::set_background_color(env, &toolbar, theme.surface)?;
        api::j_void!(env, &toolbar, "android/view/View", "setElevation", "(F)V",
            &[JValue::Float(dp(density, 4.0) as f32)])?;
        api::set_minimum_size(env, &toolbar, 0, height_px)?;
        api::set_content_description(env, &toolbar, &label)?;
        let top = api::gravity(env, "TOP");
        let bottom_g = api::gravity(env, "BOTTOM");
        let toolbar_params = jnew!(env, "android/widget/FrameLayout$LayoutParams",
            "(III)V", &[JValue::Int(-1), JValue::Int(height_px), JValue::Int(if bottom {bottom_g } else {top }), ])?;
        api::j_void!(env, &toolbar, "android/view/View", "setLayoutParams", "(Landroid/view/ViewGroup$LayoutParams;)V",
            &[JValue::Object(&toolbar_params)])?;
        let strip = api::make_linear(env, host, false, true)?;
        api::set_padding(env, &strip, dp(density, 4.0), 0, dp(density, 4.0), 0)?;
        api::j_void!(env, &strip, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(0)])?;
        let strip_params = jnew!(env, "android/widget/Toolbar$LayoutParams",
            "(II)V", &[JValue::Int(-1), JValue::Int(-1)])?;
        api::add_view(env, &toolbar, &strip, Some(&strip_params))?;
        let root = host.root.as_obj();
        api::add_view(env, root, &toolbar, Some(&toolbar_params))?;
        apply_content_margins(env, host, if bottom { 0 } else { height_px }, if bottom { height_px } else { 0 })?;
        let toolbar_global = global_ref(env, &toolbar)?;
        let strip_global = global_ref(env, &strip)?;
        // Attach layout listener.
        if let Ok(listener) = api::listener_layout_change(env, host, layout_cb) {
            let _ = api::j_void!(env, &toolbar, "android/view/View", "addOnLayoutChangeListener", "(Landroid/view/View$OnLayoutChangeListener;)V",
                &[JValue::Object(&listener)]);
        }
        Ok(Some((toolbar_global, strip_global, slots, height_px)))
    });

    match result {
        Ok(Some((toolbar, strip, slots, height_px))) => {
            let state = ToolbarUiState {
                root_handle, bottom, height_px, last_width_px: 0, toolbar, strip, overflow_button: None, slots,
                overflow_slots: Vec::new(), layout_callback_id: layout_cb, overflow_callback_id: overflow_cb,
                popup_callback_id: 0, slot_callback_ids, overflow_focus_target_id: 0, active_popup: None,
            };
            let width = host.call_ui(|env, host| {
                    let w = api::j_i32!(env, host.root.as_obj(), "android/view/View", "getWidth", "()I", &[]).unwrap_or(0)
                        - api::j_i32!(env, host.root.as_obj(), "android/view/View", "getPaddingLeft", "()I", &[]).unwrap_or(0)
                        - api::j_i32!(env, host.root.as_obj(), "android/view/View", "getPaddingRight", "()I", &[]).unwrap_or(0);
                    Ok(w)
                }).unwrap_or(0);
            {
                let mut guard = support::lock_or_recover!(host.ui_state.toolbar);
                *guard = Some(state);
            }
            if width > 0 {
                let _ = host.post_ui(move |env, host| {
                    relayout_strip(env, host, width);
                    Ok(())
                });
            }
            Ok(())
        }
        Ok(None) => {
            cleanup_toolbar_install(host, layout_cb, overflow_cb, &slot_callback_ids, &created_focus_ids);
            Ok(())
        }
        Err(err) => {
            cleanup_toolbar_install(host, layout_cb, overflow_cb, &slot_callback_ids, &created_focus_ids);
            Err(err)
        }
    }
}

fn cleanup_toolbar_install(host: &HostRuntime, layout_cb: u64, overflow_cb: u64, slot_callback_ids: &[u64],
    created_focus_ids: &Arc<Mutex<Vec<u64>>>) {
    host.unregister_callback(layout_cb);
    host.unregister_callback(overflow_cb);
    slot_callback_ids.into_iter().for_each(|id| { host.unregister_callback(*id); });
    if let Ok(ids) = created_focus_ids.lock() {
        ids.iter().copied().into_iter().for_each(|id| { bridge::unregister_focus_target(host, id); });
    }
}

fn apply_content_margins(env: &mut JNIEnv, host: &HostRuntime, top: i32, bottom: i32) -> Result<(), String> {
    let params = api::j_obj!(env, host.content.as_obj(), "android/view/View", "getLayoutParams", "()Landroid/view/ViewGroup$LayoutParams;",
        &[])?;
    jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams", "topMargin", "I", JValue::Int(top))?;
    jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams", "bottomMargin", "I", JValue::Int(bottom))?;
    api::j_void!(env, host.content.as_obj(), "android/view/View", "setLayoutParams", "(Landroid/view/ViewGroup$LayoutParams;)V",
        &[JValue::Object(&params)])?;
    api::j_void!(env, host.content.as_obj(), "android/view/View", "requestLayout", "()V", &[])
}

fn item_background<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, checked: bool,
) -> Result<Option<JObject<'local>>, String> {
    if checked {
        let theme = &host.android_theme;
        let drawable = jnew!(env, "android/graphics/drawable/GradientDrawable", "()V", &[])?;
        api::j_void!(env, &drawable, "android/graphics/drawable/GradientDrawable", "setShape", "(I)V",
            &[JValue::Int(0)])?;
        api::j_void!(env, &drawable, "android/graphics/drawable/GradientDrawable", "setCornerRadius", "(F)V",
            &[JValue::Float(dp(host.density, 6.0) as f32)])?;
        let fill = api::blend_color(theme.surface, theme.accent, 0.22);
        api::j_void!(env, &drawable, "android/graphics/drawable/GradientDrawable", "setColor", "(I)V",
            &[JValue::Int(fill)])?;
        api::j_void!(env, &drawable, "android/graphics/drawable/GradientDrawable", "setStroke", "(II)V",
            &[JValue::Int(dp(host.density, 1.0)), JValue::Int(theme.accent)])?;
        return Ok(Some(drawable));
    }
    let theme_obj = api::j_obj!(env, host.activity.as_obj(), "android/view/ContextThemeWrapper", "getTheme", "()Landroid/content/res/Resources$Theme;",
        &[])?;
    for attr_name in ["selectableItemBackgroundBorderless", "selectableItemBackground"] {
        let attr = jget_static!(env, "android/R$attr", attr_name, "I").and_then(ret_int)?;
        let tv = jnew!(env, "android/util/TypedValue", "()V", &[])?;
        let resolved = api::j_bool!(env, &theme_obj, "android/content/res/Resources$Theme", "resolveAttribute", "(ILandroid/util/TypedValue;Z)Z",
            &[JValue::Int(attr), JValue::Object(&tv), JValue::Bool(1)])?;
        if resolved {
            let resource_id = ret_int(jget_field!(env, &tv, "android/util/TypedValue", "resourceId", "I")?)?;
            if resource_id != 0 {
                if let Ok(drawable) = api::j_obj!(env, host.activity.as_obj(), "android/content/Context", "getDrawable", "(I)Landroid/graphics/drawable/Drawable;",
                    &[JValue::Int(resource_id)]) {
                    if !drawable.is_null() {
                        let _ = api::j_obj!(env, &drawable, "android/graphics/drawable/Drawable", "mutate", "()Landroid/graphics/drawable/Drawable;",
                            &[]);
                        return Ok(Some(drawable));
                    }
                }
            }
        }
    }
    Ok(None)
}

fn relayout_strip(env: &mut JNIEnv, host: &HostRuntime, width_px: i32) {
    let Some((strip, toolbar, height, bottom, root_handle, mut slots, mut overflow_button,
        overflow_focus_target_id, layout_cb, overflow_cb)) = support::lock_or_recover!(host.ui_state.toolbar).as_ref()
        .map(|state| {
            (state.strip.clone(), state.toolbar.clone(), state.height_px, state.bottom, state.root_handle,
                state.slots.clone(), state.overflow_button.clone(), state.overflow_focus_target_id,
                state.layout_callback_id, state.overflow_callback_id)
        }) else {
        return;
    };
    guard_if!(width_px <= 0);
    dismiss_popup(env, host);
    let density = host.density;
    let strip_pad = dp(density, 4.0) * 2;
    let available = (width_px - strip_pad).max(0);
    for slot in &mut slots {
        if slot.separator {
            let _ = api::j_void!(env, &slot.view, "android/view/View", "measure", "(II)V",
                &[JValue::Int(api::android_measure_spec(dp(density, 1.0), api::ANDROID_EXACTLY)), JValue::Int(api::android_measure_spec(dp(density, 24.0), api::ANDROID_EXACTLY)), ]);
            slot.width_px = dp(density, 1.0) + dp(density, 8.0);
        } else {
            let _ = api::j_void!(env, &slot.view, "android/view/View", "measure", "(II)V",
                &[JValue::Int(api::android_measure_spec(dp(density, 220.0), api::ANDROID_AT_MOST)), JValue::Int(api::android_measure_spec(height, api::ANDROID_EXACTLY)), ]);
            let measured = api::j_i32!(env, &slot.view, "android/view/View", "getMeasuredWidth", "()I", &[]).unwrap_or(0);
            slot.width_px = measured.max(dp(density, 48.0)) + dp(density, 4.0);
        }
    }
    let total: i32 = slots.iter().map(|slot| slot.width_px).sum();
    let overflow_width = dp(density, 48.0);
    let mut need_overflow = total > available;
    let capacity = if need_overflow { (available - overflow_width).max(0) } else { available };
    let mut fit = 0usize;
    let mut used = 0i32;
    if !need_overflow {
        fit = slots.len();
    } else {
        for (i, slot) in slots.iter().enumerate() {
            guard_if!(used + slot.width_px > capacity, break);
            used += slot.width_px;
            fit = i + 1;
        }
        while fit > 0 && slots[fit - 1].separator {
            fit -= 1;
        }
        let has_overflow_item = slots[fit..].iter().any(|slot| !slot.separator);
        if !has_overflow_item {
            need_overflow = false;
            fit = slots.len();
        }
    }
    let overflow_slots: Vec<ToolbarSlot> = if need_overflow {
        slots[fit..].iter().filter(|slot| !slot.separator).cloned().collect()
    } else {
        Vec::new()
    };
    let _ = api::j_void!(env, &strip, "android/view/ViewGroup", "removeAllViews", "()V", &[]);
    for slot in &slots[..fit] {
        if slot.separator {
            let params = jnew!(env, "android/widget/LinearLayout$LayoutParams",
                "(II)V", &[JValue::Int(dp(density, 1.0)), JValue::Int(dp(density, 24.0))]);
            if let Ok(params) = params {
                let _ = jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams",
                    "leftMargin", "I", JValue::Int(dp(density, 4.0)));
                let _ = jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams",
                    "rightMargin", "I", JValue::Int(dp(density, 4.0)));
                let _ = api::add_view(env, &strip, &slot.view, Some(&params));
            }
        } else {
            let params = jnew!(env, "android/widget/LinearLayout$LayoutParams",
                "(II)V", &[JValue::Int(-2), JValue::Int(-1)]);
            if let Ok(params) = params {
                let _ = jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams",
                    "leftMargin", "I", JValue::Int(dp(density, 2.0)));
                let _ = jset_field!(env, &params, "android/view/ViewGroup$MarginLayoutParams",
                    "rightMargin", "I", JValue::Int(dp(density, 2.0)));
                let _ = api::add_view(env, &strip, &slot.view, Some(&params));
            }
        }
    }
    let mut new_overflow = overflow_button.take();
    let mut new_overflow_focus = overflow_focus_target_id;
    if need_overflow {
        if new_overflow.is_none() {
            if let Ok((button, focus_id)) = create_overflow_button(env, host, overflow_cb, root_handle) {
                new_overflow = Some(button);
                new_overflow_focus = focus_id;
            }
        }
        if let Some(button) = &new_overflow {
            let params = jnew!(env, "android/widget/LinearLayout$LayoutParams",
                "(II)V", &[JValue::Int(overflow_width), JValue::Int(-1)]);
            if_ok!(params = params, let _ = api::add_view(env, &strip, button, Some(&params)););
        }
    } else if let Some(button) = &new_overflow {
        let _ = api::remove_from_parent(env, button);
    }
    {
        let mut guard = support::lock_or_recover!(host.ui_state.toolbar);
        if let Some(state) = guard.as_mut() {
            state.slots = slots;
            state.overflow_slots = overflow_slots;
            state.overflow_button = new_overflow;
            state.overflow_focus_target_id = new_overflow_focus;
            state.last_width_px = width_px;
            state.layout_callback_id = layout_cb;
            state.overflow_callback_id = overflow_cb;
            state.bottom = bottom;
            state.height_px = height;
            state.root_handle = root_handle;
            state.strip = strip;
            state.toolbar = toolbar;
        }
    }
}

fn create_overflow_button<'local>(env: &mut JNIEnv<'local>, host: &HostRuntime, callback_id: u64, root_handle: u64,
) -> Result<(GlobalRef, u64), String> {
    let density = host.density;
    let theme = host.android_theme.clone();
    let button = api::new_view(env, "android/widget/TextView", host)?;
        let obj: JObject = jobj_string(env, "\u{22ee}")?;
    api::j_void!(env, &button, "android/widget/TextView", "setText", "(Ljava/lang/CharSequence;)V",
        &[JValue::Object(&obj)])?;
    let center = api::gravity(env, "CENTER");
    api::set_gravity(env, &button, "android/widget/TextView", center)?;
    api::set_text_color(env, &button, theme.foreground)?;
    api::j_void!(env, &button, "android/widget/TextView", "setTextSize", "(IF)V",
        &[JValue::Int(0), JValue::Float(theme.resolved_text_size_px(22.0))])?;
    api::set_minimum_size(env, &button, dp(density, 48.0), dp(density, 48.0))?;
    api::set_content_description(env, &button, "More actions")?;
    if_some!(bg = item_background(env, host, false)?, api::set_background_drawable(env, &button, Some(&bg))?;);
    api::j_void!(env, &button, "android/view/View", "setClickable", "(Z)V", &[JValue::Bool(1)])?;
    api::j_void!(env, &button, "android/view/View", "setFocusable", "(Z)V", &[JValue::Bool(1)])?;
    let button_global = global_ref(env, &button)?;
    let focus_target_id = bridge::register_focus_view(host, root_handle, button_global.clone());
    let focus_listener = match api::listener_focus(env, host, focus_target_id) {
        Ok(listener) => listener, Err(err) => {
            bridge::unregister_focus_target(host, focus_target_id);
            return Err(err);
        }
    };
    api::j_void!(env, &button, "android/view/View", "setOnFocusChangeListener", "(Landroid/view/View$OnFocusChangeListener;)V",
        &[JValue::Object(&focus_listener)])?;
    let listener = api::listener_ui_click(env, host, callback_id, 0)?;
    api::j_void!(env, &button, "android/view/View", "setOnClickListener", "(Landroid/view/View$OnClickListener;)V",
        &[JValue::Object(&listener)])?;
    Ok((button_global, focus_target_id))
}

fn on_toolbar_layout(env: &mut JNIEnv, host: &HostRuntime) {
    let width = {
        let guard = support::lock_or_recover!(host.ui_state.toolbar);
        match guard.as_ref() {
            Some(state) => {
                if state.last_width_px == 0 {
                    let w = api::j_i32!(env, &state.toolbar, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
                    if w > 0 { Some(w) } else { None }
                } else {
                    let w = api::j_i32!(env, &state.toolbar, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
                    if w > 0 && w != state.last_width_px { Some(w) } else { None }
                }
            }
            None => None,
        }
    };
    if_some!(width = width, relayout_strip(env, host, width););
}

fn dismiss_popup(env: &mut JNIEnv, host: &HostRuntime) {
    let popup = {
        let mut guard = support::lock_or_recover!(host.ui_state.toolbar);
        match guard.as_mut() { Some(state) => state.active_popup.take(), None => None, }
    };
    if_some!(popup = popup, let _ = api::j_void!(env, &popup, "android/widget/PopupMenu", "dismiss", "()V", &[]););
}

fn show_overflow_menu(env: &mut JNIEnv, host: &HostRuntime) {
    let Some((overflow, slots, root_handle, old_popup_id)) = ({
        let guard = support::lock_or_recover!(host.ui_state.toolbar);
        guard.as_ref().and_then(|state| {
            state.overflow_button.clone().map(|button| {
                (button, state.overflow_slots.iter().map(|slot| ToolbarSlot {
                        view: slot.view.clone(), separator: false, label: slot.label.clone(),
                        action: slot.action.clone(), tooltip: slot.tooltip.clone(), enabled: slot.enabled,
                        checked: slot.checked, has_checked: slot.has_checked, bitmap: slot.bitmap.clone(),
                        width_px: slot.width_px, focus_target_id: slot.focus_target_id,
                    }).collect::<Vec<_>>(), state.root_handle, state.popup_callback_id)
            })
        })
    }) else {
        return;
    };
    if old_popup_id != 0 {
        host.unregister_callback(old_popup_id);
        let mut guard = support::lock_or_recover!(host.ui_state.toolbar);
        if_some!(state = guard.as_mut(), state.popup_callback_id = 0;);
    }
    dismiss_popup(env, host);
    guard_if!(slots.is_empty());
    let actions: Vec<(String, bool)> = slots.iter().map(|slot| (slot.action.clone(), slot.enabled)).collect();
    let popup_cb = host.register_callback(move |_env, host, int_arg, _l, _d, _t| {
        if let Some(slot) = actions.get(int_arg.max(0) as usize) {
            when!(slot.1 && !slot.0.is_empty(),
                host.shared.push_event(NativeEvent::ShortcutTriggered(root_handle, true, slot.0.clone())););
        }
    });
    let result = (|| -> Result<(), String> {
        let popup = jnew!(env, "android/widget/PopupMenu",
            "(Landroid/content/Context;Landroid/view/View;)V", &[JValue::Object(host.activity.as_obj()), JValue::Object(&overflow)])?;
        let menu = api::j_obj!(env, &popup, "android/widget/PopupMenu", "getMenu", "()Landroid/view/Menu;", &[])?;
        for (index, slot) in slots.iter().enumerate() {
                        let title_obj: JObject = jobj_string(env, &slot.label)?;
            let item = api::j_obj!(env, &menu, "android/view/Menu", "add", "(IIILjava/lang/CharSequence;)Landroid/view/MenuItem;",
                &[JValue::Int(0), JValue::Int(index as i32), JValue::Int(index as i32), JValue::Object(&title_obj), ])?;
            if let Some(bitmap) = &slot.bitmap {
                let resources = api::j_obj!(env, host.activity.as_obj(), "android/content/ContextWrapper", "getResources", "()Landroid/content/res/Resources;",
                    &[])?;
                if let Ok(bd) = jnew!(env, "android/graphics/drawable/BitmapDrawable",
                    "(Landroid/content/res/Resources;Landroid/graphics/Bitmap;)V", &[JValue::Object(&resources), JValue::Object(bitmap)]) {
                    let _ = api::j_ignore!(env, &item, "android/view/MenuItem", "setIcon", "(Landroid/graphics/drawable/Drawable;)Landroid/view/MenuItem;",
                        &[JValue::Object(&bd)]);
                }
            }
            if slot.has_checked {
                let _ = api::j_ignore!(env, &item, "android/view/MenuItem", "setCheckable", "(Z)Landroid/view/MenuItem;",
                    &[JValue::Bool(1)]);
                let _ = api::j_ignore!(env, &item, "android/view/MenuItem", "setChecked", "(Z)Landroid/view/MenuItem;",
                    &[JValue::Bool(bool_arg(slot.checked))]);
            }
            let _ = api::j_ignore!(env, &item, "android/view/MenuItem", "setEnabled", "(Z)Landroid/view/MenuItem;",
                &[JValue::Bool(bool_arg(slot.enabled))]);
            if !slot.tooltip.is_empty() && api::sdk_int(env) >= 26 {
                if let Ok(tip) = jstring(env, &slot.tooltip) {
                    let tip_obj: JObject = tip.into();
                    let _ = api::j_ignore!(env, &item, "android/view/MenuItem", "setTooltipText", "(Ljava/lang/CharSequence;)Landroid/view/MenuItem;",
                        &[JValue::Object(&tip_obj)]);
                }
            }
        }
        let listener = api::listener_menu_item_click(env, host, popup_cb)?;
        api::j_void!(env, &popup, "android/widget/PopupMenu", "setOnMenuItemClickListener", "(Landroid/widget/PopupMenu$OnMenuItemClickListener;)V",
            &[JValue::Object(&listener)])?;
        api::j_void!(env, &popup, "android/widget/PopupMenu", "show", "()V", &[])?;
        let popup_global = global_ref(env, &popup)?;
        let mut guard = support::lock_or_recover!(host.ui_state.toolbar);
        if let Some(state) = guard.as_mut() {
            state.active_popup = Some(popup_global);
            state.popup_callback_id = popup_cb;
        }
        Ok(())
    })();
    when!(result.is_err(), host.unregister_callback(popup_cb););
}

fn remove_in_env(env: &mut JNIEnv, host: &HostRuntime, state: ToolbarUiState) {
    if let Some(popup) = &state.active_popup {
        let _ = api::j_void!(env, popup, "android/widget/PopupMenu", "dismiss", "()V", &[]);
    }
    let _ = api::remove_from_parent(env, &state.toolbar);
    let _ = apply_content_margins(env, host, 0, 0);
    host.unregister_callback(state.layout_callback_id);
    host.unregister_callback(state.overflow_callback_id);
    when!(state.popup_callback_id != 0, host.unregister_callback(state.popup_callback_id););
    (&state.slot_callback_ids).into_iter().for_each(|id| { host.unregister_callback(*id); });
    for slot in &state.slots {
        when!(slot.focus_target_id != 0, bridge::unregister_focus_target(host, slot.focus_target_id););
        if_some!(bitmap = &slot.bitmap, api::recycle_bitmap(env, bitmap.as_obj()););
    }
    when!(state.overflow_focus_target_id != 0, bridge::unregister_focus_target(host, state.overflow_focus_target_id););
}

fn remove_sync(host: &HostRuntime) -> Result<(), String> {
    host.call_ui(move |env, host| {
        let state = support::lock_or_recover!(host.ui_state.toolbar).take();
        if_some!(state = state, remove_in_env(env, host, state););
        Ok(())
    })
}

pub(in crate::ports::android) fn remove(host: &HostRuntime) {
    let _ = host.post_ui(move |env, host| {
        let state = support::lock_or_recover!(host.ui_state.toolbar).take();
        if_some!(state = state, remove_in_env(env, host, state););
        Ok(())
    });
}

pub(in crate::ports::android) fn teardown(env: &mut JNIEnv, host: &HostRuntime) {
    let state = support::lock_or_recover!(host.ui_state.toolbar).take();
    if_some!(state = state, remove_in_env(env, host, state););
}
