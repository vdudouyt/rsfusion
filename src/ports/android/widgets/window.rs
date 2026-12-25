//! Native Android window roots: main Activity window and modal Dialog windows,
//! including dialog sizing/clamping, title layout and cancel/dismiss events.

use super::super::android_api as api;
use super::super::bridge::{self, HostRuntime, NativeEvent};
use super::super::jni_support::*;
use super::super::runtime::{DialogUiState, ViewEntry};
use super::super::{support, AndroidBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use jni::objects::{GlobalRef, JObject, JValue};
use jni::JNIEnv;

pub(super) fn create(backend: &mut AndroidBackend, id: EltId, handle: u64) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let is_dialog = backend
        .windows
        .get(&id)
        .is_some_and(|entry| entry.is_dialog);
    if !is_dialog {
        host.main_window_handle.store(handle, std::sync::atomic::Ordering::SeqCst);
        host.ui_state
            .views
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                handle,
                ViewEntry {
                    view: host.content.clone(),
                    parent: None,
                    window: handle,
                },
            );
        return true;
    }
    let theme = host.android_theme.clone();
    let density = host.density;
    let cancel_cb = host.register_callback(move |_env, host, _i, _l, _d, _t| {
        let mut cancelled = false;
        {
            let mut windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(state) = windows.get_mut(&handle) {
                if state.destroyed || state.dismissing || !state.shown {
                    return;
                }
                state.shown = false;
                state.global_layout_installed = false;
                if !state.cancel_notified {
                    state.cancel_notified = true;
                    cancelled = true;
                }
            }
        }
        bridge::clear_pending_focus_for_window(host, handle);
        host.ui_state
            .shortcuts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .consumed
            .clear();
        if cancelled {
            host.shared.push_event(NativeEvent::WindowCancelled(handle));
        }
    });
    let layout_cb = host.register_callback(move |env, host, _i, _l, _d, _t| {
        reflow_dialog(env, host, handle);
    });
    let insets_cb = host.register_callback(move |env, host, _i, _l, _d, _t| {
        let wrapper = host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&handle)
            .map(|state| state.wrapper.clone());
        if let Some(wrapper) = wrapper {
            if let Ok(insets) = api::call_obj(
                env,
                &wrapper,
                "android/view/View",
                "getRootWindowInsets",
                "()Landroid/view/WindowInsets;",
                &[],
            ) {
                if !insets.is_null() {
                    if let Ok(global) = global_ref(env, &insets) {
                        let mut windows = host
                            .ui_state
                            .dialog_windows
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if let Some(state) = windows.get_mut(&handle) {
                            state.cached_insets = Some(global);
                        }
                    }
                }
            }
        }
        reflow_dialog(env, host, handle);
    });
    let result = host.call_ui(move |env, host| {
        let dialog = new_object(
            env,
            "dev/rsfusion/android/host/AndroidHost$KeyDialog",
            "(Landroid/content/Context;Ldev/rsfusion/android/host/AndroidHost;J)V",
            &[
                JValue::Object(host.activity.as_obj()),
                JValue::Object(host.ui.as_obj()),
                JValue::Long(handle as i64),
            ],
        )?;
        // FEATURE_NO_TITLE = 1
        let _ = api::call_ignore(
            env,
            &dialog,
            "android/app/Dialog",
            "requestWindowFeature",
            "(I)Z",
            &[JValue::Int(1)],
        );
        let wrapper = api::new_view(env, "android/widget/LinearLayout", host)?;
        api::call_void(env, &wrapper, "android/widget/LinearLayout", "setOrientation", "(I)V", &[JValue::Int(1)])?;
        api::set_background_color(env, &wrapper, theme.background)?;
        let pad = ((16.0f32 * density).round() as i32).max(1);
        api::set_padding(env, &wrapper, pad, pad, pad, pad)?;
        if let Ok(insets_listener) = api::listener_window_insets(env, host, insets_cb) {
            let _ = api::call_void(
                env,
                &wrapper,
                "android/view/View",
                "setOnApplyWindowInsetsListener",
                "(Landroid/view/View$OnApplyWindowInsetsListener;)V",
                &[JValue::Object(&insets_listener)],
            );
        }

        let title = api::new_view(env, "android/widget/TextView", host)?;
        api::set_text_color(env, &title, theme.foreground)?;
        if let Ok(tf) = super::super::theme::typeface_for(env, "sans-serif", true, false) {
            let _ = api::call_void(
                env,
                &title,
                "android/widget/TextView",
                "setTypeface",
                "(Landroid/graphics/Typeface;)V",
                &[JValue::Object(&tf)],
            );
        }
        let _ = api::call_void(
            env,
            &title,
            "android/widget/TextView",
            "setTextSize",
            "(IF)V",
            &[
                JValue::Int(0),
                JValue::Float(theme.resolved_text_size_px(18.0)),
            ],
        );
        let start_center = api::gravity(env, "START") | api::gravity(env, "CENTER_VERTICAL");
        api::set_gravity(env, &title, "android/widget/TextView", start_center)?;
        api::set_visibility(env, &title, api::VIEW_GONE)?;
        let title_params = new_object(
            env,
            "android/widget/LinearLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(-2)],
        )?;
        set_field(
            env,
            &title_params,
            "android/view/ViewGroup$MarginLayoutParams",
            "bottomMargin",
            "I",
            JValue::Int(((8.0f32 * density).round() as i32).max(1)),
        )?;
        api::add_view(env, &wrapper, &title, Some(&title_params))?;

        let content = api::new_view(env, "android/widget/FrameLayout", host)?;
        api::set_background_color(env, &content, theme.background)?;
        api::call_void(env, &content, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &content, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(1)])?;
        let content_params = new_object(
            env,
            "android/widget/LinearLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(0), JValue::Int(0)],
        )?;
        api::add_view(env, &wrapper, &content, Some(&content_params))?;

        let dialog_params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-2), JValue::Int(-2)],
        )?;
        api::call_void(
            env,
            &dialog,
            "android/app/Dialog",
            "setContentView",
            "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
            &[JValue::Object(&wrapper), JValue::Object(&dialog_params)],
        )?;
        api::call_void(env, &dialog, "android/app/Dialog", "setCancelable", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &dialog, "android/app/Dialog", "setCanceledOnTouchOutside", "(Z)V", &[JValue::Bool(0)])?;
        if let Ok(window) = api::call_obj(env, &dialog, "android/app/Dialog", "getWindow", "()Landroid/view/Window;", &[]) {
            if !window.is_null() {
                if let Ok(color_drawable) = new_object(
                    env,
                    "android/graphics/drawable/ColorDrawable",
                    "(I)V",
                    &[JValue::Int(theme.background)],
                ) {
                    let _ = api::call_void(
                        env,
                        &window,
                        "android/view/Window",
                        "setBackgroundDrawable",
                        "(Landroid/graphics/drawable/Drawable;)V",
                        &[JValue::Object(&color_drawable)],
                    );
                }
                let hidden = get_static_field(
                    env,
                    "android/view/WindowManager$LayoutParams",
                    "SOFT_INPUT_STATE_HIDDEN",
                    "I",
                )
                .and_then(ret_int)
                .unwrap_or(2);
                let pan = get_static_field(
                    env,
                    "android/view/WindowManager$LayoutParams",
                    "SOFT_INPUT_ADJUST_PAN",
                    "I",
                )
                .and_then(ret_int)
                .unwrap_or(0x20);
                let _ = api::call_void(
                    env,
                    &window,
                    "android/view/Window",
                    "setSoftInputMode",
                    "(I)V",
                    &[JValue::Int(hidden | pan)],
                );
                if let Ok(attrs) = api::call_obj(
                    env,
                    &window,
                    "android/view/Window",
                    "getAttributes",
                    "()Landroid/view/WindowManager$LayoutParams;",
                    &[],
                ) {
                    let _ = set_field(
                        env,
                        &attrs,
                        "android/view/WindowManager$LayoutParams",
                        "width",
                        "I",
                        JValue::Int(-2),
                    );
                    let _ = set_field(
                        env,
                        &attrs,
                        "android/view/WindowManager$LayoutParams",
                        "height",
                        "I",
                        JValue::Int(-2),
                    );
                    let center = api::gravity(env, "CENTER");
                    let _ = set_field(
                        env,
                        &attrs,
                        "android/view/WindowManager$LayoutParams",
                        "gravity",
                        "I",
                        JValue::Int(center),
                    );
                    let _ = api::call_void(
                        env,
                        &window,
                        "android/view/Window",
                        "setAttributes",
                        "(Landroid/view/WindowManager$LayoutParams;)V",
                        &[JValue::Object(&attrs)],
                    );
                }
            }
        }
        let cancel_listener = api::listener_dialog_cancel(env, host, cancel_cb)?;
        api::call_void(
            env,
            &dialog,
            "android/app/Dialog",
            "setOnCancelListener",
            "(Landroid/content/DialogInterface$OnCancelListener;)V",
            &[JValue::Object(&cancel_listener)],
        )?;
        let dismiss_listener = api::listener_dialog_dismiss(env, host, cancel_cb)?;
        api::call_void(
            env,
            &dialog,
            "android/app/Dialog",
            "setOnDismissListener",
            "(Landroid/content/DialogInterface$OnDismissListener;)V",
            &[JValue::Object(&dismiss_listener)],
        )?;
        let dialog_global = global_ref(env, &dialog)?;
        let wrapper_global = global_ref(env, &wrapper)?;
        let content_global = global_ref(env, &content)?;
        let title_global = global_ref(env, &title)?;
        Ok((dialog_global, wrapper_global, content_global, title_global))
    });
    let Ok((dialog, wrapper, content, title_view)) = result else {
        support::log_error("dialog window creation failed");
        host.unregister_callback(cancel_cb);
        host.unregister_callback(layout_cb);
        host.unregister_callback(insets_cb);
        return false;
    };
    host.ui_state
        .views
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            ViewEntry {
                view: content.clone(),
                parent: None,
                window: handle,
            },
        );
    host.ui_state
        .dialog_windows
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            DialogUiState {
                dialog,
                wrapper,
                content,
                title_view,
                desired_width: 0,
                desired_height: 0,
                applied_width: 0,
                applied_height: 0,
                last_width: 0,
                last_height: 0,
                shown: false,
                dismissing: false,
                destroyed: false,
                cancel_notified: false,
                global_layout_installed: false,
                layout_callback_id: layout_cb,
                cancel_callback_id: cancel_cb,
                insets_callback_id: insets_cb,
                cached_insets: None,
            },
        );
    true
}

pub(in crate::ports::android) fn remove_toolbar(host: &HostRuntime) {
    super::toolbar::remove(host);
}

pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId, handle: u64) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let _ = id;
    let state = host
        .ui_state
        .dialog_windows
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&handle);
    let Some(state) = state else {
        return;
    };
    host.unregister_callback(state.layout_callback_id);
    host.unregister_callback(state.cancel_callback_id);
    host.unregister_callback(state.insets_callback_id);
    bridge::clear_pending_focus_for_window(&host, handle);
    let _ = host.call_ui(move |env, _host| {
        let _ = api::call_void(env, &state.dialog, "android/app/Dialog", "dismiss", "()V", &[]);
        Ok(())
    });
}

pub(super) fn apply(
    backend: &mut AndroidBackend,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Title, PropValue::Text(title)) => {
            set_title(backend, handle, title);
            true
        }
        (PropKind::Geometry, _) | (PropKind::MinimumSize, _) => true,
        _ => false,
    }
}

fn set_title(backend: &AndroidBackend, window_handle: u64, title: &str) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let title = title.to_string();
    let _ = host.post_ui(move |env, host| {
        let is_dialog = host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&window_handle);
        if is_dialog {
            let (dialog, title_view) = {
                let windows = host
                    .ui_state
                    .dialog_windows
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                match windows.get(&window_handle) {
                    Some(state) => (state.dialog.clone(), state.title_view.clone()),
                    None => return Ok(()),
                }
            };
            let value = jstring(env, &title)?;
            let obj: JObject = value.into();
            let _ = api::call_void(
                env,
                &dialog,
                "android/app/Dialog",
                "setTitle",
                "(Ljava/lang/CharSequence;)V",
                &[JValue::Object(&obj)],
            );
            api::set_text(env, &title_view, &title)?;
            api::set_visibility(
                env,
                &title_view,
                if title.is_empty() {
                    api::VIEW_GONE
                } else {
                    api::VIEW_VISIBLE
                },
            )?;
            reflow_dialog(env, host, window_handle);
        } else {
            let value = jstring(env, &title)?;
            let obj: JObject = value.into();
            let _ = api::call_void(
                env,
                host.activity.as_obj(),
                "android/app/Activity",
                "setTitle",
                "(Ljava/lang/CharSequence;)V",
                &[JValue::Object(&obj)],
            );
        }
        Ok(())
    });
}

pub(in crate::ports::android) fn set_dialog_requested_size(
    host: &HostRuntime,
    handle: u64,
    width_px: i32,
    height_px: i32,
) -> Result<(i32, i32), String> {
    host.call_ui(move |env, host| {
        let exists = host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&handle);
        if !exists {
            return Ok((width_px.max(1), height_px.max(1)));
        }
        {
            let mut windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(state) = windows.get_mut(&handle) {
                state.desired_width = width_px.max(1);
                state.desired_height = height_px.max(1);
            }
        }
        apply_clamped_size(env, host, handle);
        let (w, h) = {
            let windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state_content_size(env, windows.get(&handle))
        };
        Ok((w, h))
    })
}

fn state_content_size(env: &mut JNIEnv, state: Option<&DialogUiState>) -> (i32, i32) {
    let Some(state) = state else {
        return (0, 0);
    };
    let w = if state.applied_width > 0 {
        state.applied_width
    } else {
        let cw = api::call_i32(env, &state.content, "android/view/View", "getWidth", "()I", &[])
            .unwrap_or(0);
        if cw > 0 {
            cw
        } else {
            state.desired_width
        }
    };
    let h = if state.applied_height > 0 {
        state.applied_height
    } else {
        let ch = api::call_i32(env, &state.content, "android/view/View", "getHeight", "()I", &[])
            .unwrap_or(0);
        if ch > 0 {
            ch
        } else {
            state.desired_height
        }
    };
    (w, h)
}

pub(in crate::ports::android) fn show_dialog(
    host: &HostRuntime,
    handle: u64,
) -> Result<(i32, i32), String> {
    host.call_ui(move |env, host| {
        let state_ref = {
            let windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match windows.get(&handle) {
                Some(state) if !state.destroyed => {
                    (state.dialog.clone(), state.wrapper.clone(), state.layout_callback_id)
                }
                _ => return Ok((0, 0)),
            }
        };
        let (dialog, wrapper, layout_cb) = state_ref;
        {
            let mut windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(state) = windows.get_mut(&handle) {
                if state.shown {
                    return Ok(state_content_size(env, Some(state)));
                }
                state.cancel_notified = false;
                state.dismissing = false;
            }
        }
        apply_clamped_size(env, host, handle);
        if api::call_void(env, &dialog, "android/app/Dialog", "show", "()V", &[]).is_err() {
            support::log_error("dialog window show failed");
            bridge::clear_pending_focus_for_window(host, handle);
            return Ok((0, 0));
        }
        {
            let mut windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(state) = windows.get_mut(&handle) {
                state.shown = true;
            }
        }
        if let Ok(window) = api::call_obj(env, &dialog, "android/app/Dialog", "getWindow", "()Landroid/view/Window;", &[]) {
            if !window.is_null() {
                let _ = api::call_void(
                    env,
                    &window,
                    "android/view/Window",
                    "setLayout",
                    "(II)V",
                    &[JValue::Int(-2), JValue::Int(-2)],
                );
            }
        }
        apply_clamped_size(env, host, handle);
        // Install one-shot/delayed layout checks after showing.
        if !host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&handle)
            .is_some_and(|state| state.global_layout_installed)
        {
            if let Ok(listener) = api::listener_global_layout(env, host, layout_cb) {
                if let Ok(observer) = api::call_obj(
                    env,
                    &wrapper,
                    "android/view/View",
                    "getViewTreeObserver",
                    "()Landroid/view/ViewTreeObserver;",
                    &[],
                ) {
                    let _ = api::call_void(
                        env,
                        &observer,
                        "android/view/ViewTreeObserver",
                        "addOnGlobalLayoutListener",
                        "(Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;)V",
                        &[JValue::Object(&listener)],
                    );
                }
            }
            if let Ok(runnable) = api::listener_runnable(env, host, layout_cb) {
                let _ = api::call_ignore(
                    env,
                    &wrapper,
                    "android/view/View",
                    "post",
                    "(Ljava/lang/Runnable;)Z",
                    &[JValue::Object(&runnable)],
                );
            }
            {
                let mut windows = host
                    .ui_state
                    .dialog_windows
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(state) = windows.get_mut(&handle) {
                    state.global_layout_installed = true;
                }
            }
        }
        bridge::apply_pending_focus_for_window(env, host, Some(handle));
        host.ui_state
            .shortcuts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .consumed
            .clear();
        let (w, h) = {
            let windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            state_content_size(env, windows.get(&handle))
        };
        Ok((w, h))
    })
}

pub(in crate::ports::android) fn dismiss_dialog(
    host: &HostRuntime,
    handle: u64,
) -> Result<(), String> {
    host.call_ui(move |env, host| {
        let dialog = {
            let mut windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match windows.get_mut(&handle) {
                Some(state) => {
                    if state.destroyed {
                        return Ok(());
                    }
                    state.dismissing = true;
                    state.shown = false;
                    state.dialog.clone()
                }
                None => return Ok(()),
            }
        };
        let _ = api::call_void(env, &dialog, "android/app/Dialog", "dismiss", "()V", &[]);
        bridge::clear_pending_focus_for_window(host, handle);
        host.ui_state
            .shortcuts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .consumed
            .clear();
        Ok(())
    })
}

fn available_window_area_px(
    env: &mut JNIEnv,
    dialog: &GlobalRef,
    wrapper: Option<&GlobalRef>,
    cached_insets: Option<&GlobalRef>,
) -> (i32, i32) {
    let mut avail_w = 0i32;
    let mut avail_h = 0i32;
    let decor = match api::call_obj(
        env,
        dialog,
        "android/app/Dialog",
        "getWindow",
        "()Landroid/view/Window;",
        &[],
    )
    .and_then(|window| {
        api::call_obj(
            env,
            &window,
            "android/view/Window",
            "getDecorView",
            "()Landroid/view/View;",
            &[],
        )
    }) {
        Ok(decor) => decor,
        Err(_) => return (1, 1),
    };
    if api::sdk_int(env) >= 30 {
        if let Ok(context) = api::call_obj(
            env,
            dialog,
            "android/app/Dialog",
            "getContext",
            "()Landroid/content/Context;",
            &[],
        ) {
            let service_name = match jstring(env, "window") {
                Ok(s) => JObject::from(s),
                Err(_) => JObject::null(),
            };
            if let Ok(wm) = api::call_obj(
                env,
                &context,
                "android/content/Context",
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&service_name)],
            ) {
                if !wm.is_null() {
                    if let Ok(metrics) = api::call_obj(
                        env,
                        &wm,
                        "android/view/WindowManager",
                        "getCurrentWindowMetrics",
                        "()Landroid/view/WindowMetrics;",
                        &[],
                    ) {
                        if let Ok(bounds) = api::call_obj(
                            env,
                            &metrics,
                            "android/view/WindowMetrics",
                            "getBounds",
                            "()Landroid/graphics/Rect;",
                            &[],
                        ) {
                            let width = api::call_i32(env, &bounds, "android/graphics/Rect", "width", "()I", &[]).unwrap_or(0);
                            let height = api::call_i32(env, &bounds, "android/graphics/Rect", "height", "()I", &[]).unwrap_or(0);
                            let mut left = 0i32;
                            let mut top = 0i32;
                            let mut right = 0i32;
                            let mut bottom = 0i32;
                            let wrapper_insets = wrapper.and_then(|wrapper| {
                                api::call_obj(
                                    env,
                                    wrapper,
                                    "android/view/View",
                                    "getRootWindowInsets",
                                    "()Landroid/view/WindowInsets;",
                                    &[],
                                )
                                .ok()
                            });
                            let decor_insets = api::call_obj(
                                env,
                                &decor,
                                "android/view/View",
                                "getRootWindowInsets",
                                "()Landroid/view/WindowInsets;",
                                &[],
                            )
                            .ok();
                            for insets in [
                                cached_insets.map(|value| value.as_obj()),
                                wrapper_insets.as_ref(),
                                decor_insets.as_ref(),
                            ] {
                                let Some(insets) = insets else {
                                    continue;
                                };
                                if insets.is_null() {
                                    continue;
                                }
                                let (l, t, r, b) = insets_edges(env, insets);
                                left = left.max(l);
                                top = top.max(t);
                                right = right.max(r);
                                bottom = bottom.max(b);
                            }
                            avail_w = width - left - right;
                            avail_h = height - top - bottom;
                        }
                    }
                }
            }
        }
    }
    let visible = new_object(env, "android/graphics/Rect", "()V", &[]);
    if let Ok(visible) = visible {
        let _ = api::call_void(
            env,
            &decor,
            "android/view/View",
            "getWindowVisibleDisplayFrame",
            "(Landroid/graphics/Rect;)V",
            &[JValue::Object(&visible)],
        );
        let vw = api::call_i32(env, &visible, "android/graphics/Rect", "width", "()I", &[]).unwrap_or(0);
        let vh = api::call_i32(env, &visible, "android/graphics/Rect", "height", "()I", &[]).unwrap_or(0);
        if vw > 0 && vh > 0 {
            if avail_w <= 0 || avail_h <= 0 {
                avail_w = vw;
                avail_h = vh;
            } else {
                avail_w = avail_w.min(vw);
                avail_h = avail_h.min(vh);
            }
        }
    }
    if avail_w <= 0 || avail_h <= 0 {
        if let Ok(context) = api::call_obj(
            env,
            dialog,
            "android/app/Dialog",
            "getContext",
            "()Landroid/content/Context;",
            &[],
        ) {
            if let Ok(app_context) = api::call_obj(
                env,
                &context,
                "android/content/Context",
                "getApplicationContext",
                "()Landroid/content/Context;",
                &[],
            ) {
                if !app_context.is_null() {
                    let service_name = match jstring(env, "window") {
                        Ok(s) => JObject::from(s),
                        Err(_) => JObject::null(),
                    };
                    if let Ok(wm) = api::call_obj(
                        env,
                        &app_context,
                        "android/content/Context",
                        "getSystemService",
                        "(Ljava/lang/String;)Ljava/lang/Object;",
                        &[JValue::Object(&service_name)],
                    ) {
                        if !wm.is_null() {
                            if let Ok(display) = api::call_obj(
                                env,
                                &wm,
                                "android/view/WindowManager",
                                "getDefaultDisplay",
                                "()Landroid/view/Display;",
                                &[],
                            ) {
                                if !display.is_null() {
                                    if let Ok(metrics) = new_object(env, "android/util/DisplayMetrics", "()V", &[]) {
                                        let _ = api::call_void(
                                            env,
                                            &display,
                                            "android/view/Display",
                                            "getRealMetrics",
                                            "(Landroid/util/DisplayMetrics;)V",
                                            &[JValue::Object(&metrics)],
                                        );
                                        let w = get_field(env, &metrics, "android/util/DisplayMetrics", "widthPixels", "I")
                                            .and_then(ret_int)
                                            .unwrap_or(0);
                                        let h = get_field(env, &metrics, "android/util/DisplayMetrics", "heightPixels", "I")
                                            .and_then(ret_int)
                                            .unwrap_or(0);
                                        if w > 0 && h > 0 {
                                            avail_w = w;
                                            avail_h = h;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    (avail_w.max(1), avail_h.max(1))
}

fn insets_edges(env: &mut JNIEnv, insets: &JObject<'_>) -> (i32, i32, i32, i32) {
    let mut left = 0;
    let mut top = 0;
    let mut right = 0;
    let mut bottom = 0;
    for kind in ["systemBars", "ime"] {
        let kind_id = call_static_method(
            env,
            "android/view/WindowInsets$Type",
            kind,
            "()I",
            &[],
        )
        .and_then(ret_int)
        .unwrap_or(0);
        if let Ok(edge) = api::call_obj(
            env,
            insets,
            "android/view/WindowInsets",
            "getInsets",
            "(I)Landroid/graphics/Insets;",
            &[JValue::Int(kind_id)],
        ) {
            if !edge.is_null() {
                left = left.max(
                    get_field(env, &edge, "android/graphics/Insets", "left", "I")
                        .and_then(ret_int)
                        .unwrap_or(0),
                );
                top = top.max(
                    get_field(env, &edge, "android/graphics/Insets", "top", "I")
                        .and_then(ret_int)
                        .unwrap_or(0),
                );
                right = right.max(
                    get_field(env, &edge, "android/graphics/Insets", "right", "I")
                        .and_then(ret_int)
                        .unwrap_or(0),
                );
                bottom = bottom.max(
                    get_field(env, &edge, "android/graphics/Insets", "bottom", "I")
                        .and_then(ret_int)
                        .unwrap_or(0),
                );
            }
        }
    }
    (left, top, right, bottom)
}

fn title_block_height_px(env: &mut JNIEnv, state: &DialogUiState, max_width: i32) -> i32 {
    let visibility = api::call_i32(
        env,
        &state.title_view,
        "android/view/View",
        "getVisibility",
        "()I",
        &[],
    )
    .unwrap_or(api::VIEW_GONE);
    if visibility != api::VIEW_VISIBLE {
        return 0;
    }
    let _ = api::call_void(
        env,
        &state.title_view,
        "android/view/View",
        "measure",
        "(II)V",
        &[
            JValue::Int(api::android_measure_spec(max_width.max(1), api::ANDROID_AT_MOST)),
            JValue::Int(api::android_measure_spec(0, api::ANDROID_UNSPECIFIED)),
        ],
    );
    let height = api::call_i32(
        env,
        &state.title_view,
        "android/view/View",
        "getMeasuredHeight",
        "()I",
        &[],
    )
    .unwrap_or(0);
    let mut bottom_margin = 0;
    if let Ok(params) = api::call_obj(
        env,
        &state.title_view,
        "android/view/View",
        "getLayoutParams",
        "()Landroid/view/ViewGroup$LayoutParams;",
        &[],
    ) {
        bottom_margin = get_field(
            env,
            &params,
            "android/view/ViewGroup$MarginLayoutParams",
            "bottomMargin",
            "I",
        )
        .and_then(ret_int)
        .unwrap_or(0);
    }
    (height + bottom_margin).max(0)
}

fn apply_clamped_size(env: &mut JNIEnv, host: &HostRuntime, handle: u64) {
    let snapshot = {
        let windows = host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match windows.get(&handle) {
            Some(state) => {
                if state.destroyed || state.desired_width <= 0 || state.desired_height <= 0 {
                    return;
                }
                Some((
                    state.dialog.clone(),
                    state.wrapper.clone(),
                    state.content.clone(),
                    state.title_view.clone(),
                    state.desired_width,
                    state.desired_height,
                    state.applied_width,
                    state.applied_height,
                    state.shown,
                    state.title_view.clone(),
                ))
            }
            None => None,
        }
    };
    let Some((
        dialog,
        wrapper,
        content,
        _title_view,
        desired_w,
        desired_h,
        applied_w,
        applied_h,
        shown,
        _title2,
    )) = snapshot
    else {
        return;
    };
    let density = host.density;
    let cached_insets = host
        .ui_state
        .dialog_windows
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&handle)
        .and_then(|state| state.cached_insets.clone());
    let (area_w, area_h) =
        available_window_area_px(env, &dialog, Some(&wrapper), cached_insets.as_ref());
    let outer_margin = ((8.0f32 * density).round() as i32).max(1);
    let pad_h = api::call_i32(env, &wrapper, "android/view/View", "getPaddingLeft", "()I", &[]).unwrap_or(0)
        + api::call_i32(env, &wrapper, "android/view/View", "getPaddingRight", "()I", &[]).unwrap_or(0);
    let pad_v = api::call_i32(env, &wrapper, "android/view/View", "getPaddingTop", "()I", &[]).unwrap_or(0)
        + api::call_i32(env, &wrapper, "android/view/View", "getPaddingBottom", "()I", &[]).unwrap_or(0);
    let max_w = (area_w - outer_margin * 2 - pad_h).max(1);
    let state_snapshot = {
        let windows = host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        windows.get(&handle).and_then(|state| state.cloned_for_title())
    };
    let title_h = match state_snapshot {
        Some(title_state) => title_block_height_px(env, &title_state, max_w),
        None => 0,
    };
    let max_h = (area_h - outer_margin * 2 - pad_v - title_h).max(1);
    let new_w = desired_w.min(max_w).max(1);
    let new_h = desired_h.min(max_h).max(1);
    let changed = new_w != applied_w || new_h != applied_h;
    if let Ok(params) = api::call_obj(
        env,
        &content,
        "android/view/View",
        "getLayoutParams",
        "()Landroid/view/ViewGroup$LayoutParams;",
        &[],
    ) {
        let _ = set_field(
            env,
            &params,
            "android/view/ViewGroup$LayoutParams",
            "width",
            "I",
            JValue::Int(new_w),
        );
        let _ = set_field(
            env,
            &params,
            "android/view/ViewGroup$LayoutParams",
            "height",
            "I",
            JValue::Int(new_h),
        );
        let _ = api::call_void(
            env,
            &content,
            "android/view/View",
            "setLayoutParams",
            "(Landroid/view/ViewGroup$LayoutParams;)V",
            &[JValue::Object(&params)],
        );
        let _ = api::call_void(env, &wrapper, "android/view/View", "requestLayout", "()V", &[]);
    }
    {
        let mut windows = host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(state) = windows.get_mut(&handle) {
            state.applied_width = new_w;
            state.applied_height = new_h;
        }
    }
    if changed && shown {
        host.shared
            .push_event(NativeEvent::WindowResized(handle, new_w, new_h));
    }
}

// Small helper to clone just the title-related fields without cloning GlobalRefs
// in a separate type: we keep a tiny wrapper around DialogUiState-like data.
trait TitleStateClone {
    fn cloned_for_title(&self) -> Option<DialogUiState>;
}
impl TitleStateClone for DialogUiState {
    fn cloned_for_title(&self) -> Option<DialogUiState> {
        Some(DialogUiState {
            dialog: self.dialog.clone(),
            wrapper: self.wrapper.clone(),
            content: self.content.clone(),
            title_view: self.title_view.clone(),
            desired_width: self.desired_width,
            desired_height: self.desired_height,
            applied_width: self.applied_width,
            applied_height: self.applied_height,
            last_width: self.last_width,
            last_height: self.last_height,
            shown: self.shown,
            dismissing: self.dismissing,
            destroyed: self.destroyed,
            cancel_notified: self.cancel_notified,
            global_layout_installed: self.global_layout_installed,
            layout_callback_id: self.layout_callback_id,
            cancel_callback_id: self.cancel_callback_id,
            insets_callback_id: self.insets_callback_id,
            cached_insets: self.cached_insets.clone(),
        })
    }
}

fn reflow_dialog(env: &mut JNIEnv, host: &HostRuntime, handle: u64) {
    let (shown, destroyed, applied_w, applied_h, content, last_w, last_h, layout_cb) = {
        let windows = host
            .ui_state
            .dialog_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match windows.get(&handle) {
            Some(state) => (
                state.shown,
                state.destroyed,
                state.applied_width,
                state.applied_height,
                state.content.clone(),
                state.last_width,
                state.last_height,
                state.layout_callback_id,
            ),
            None => return,
        }
    };
    if destroyed || !shown {
        return;
    }
    let _ = (applied_w, applied_h, layout_cb);
    apply_clamped_size(env, host, handle);
    bridge::apply_pending_focus_for_window(env, host, Some(handle));
    let w = api::call_i32(env, &content, "android/view/View", "getWidth", "()I", &[]).unwrap_or(0);
    let h = api::call_i32(env, &content, "android/view/View", "getHeight", "()I", &[]).unwrap_or(0);
    if w > 0 && h > 0 && (w != last_w || h != last_h) {
        {
            let mut windows = host
                .ui_state
                .dialog_windows
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(state) = windows.get_mut(&handle) {
                state.last_width = w;
                state.last_height = h;
            }
        }
        host.shared
            .push_event(NativeEvent::WindowResized(handle, w, h));
    }
}
