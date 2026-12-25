//! Native `<Splitter>` with per-pane clipping FrameLayout hosts, divider drag
//! and weighted shares preserved from the former Java `SplitterView`.

use super::super::android_api as api;
use super::super::bridge;
use super::super::jni_support::{call_method, global_ref, int_array, new_object, ret_void};
use super::super::support;
use super::super::AndroidBackend;
use crate::tree::{EltId, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind};
use jni::objects::{GlobalRef, JValue};
use std::collections::HashMap;

pub(in crate::ports::android) struct PaneChild {
    pub id: EltId,
    pub view: GlobalRef,
    pub fill_host: bool,
    pub has_geometry: bool,
    pub abs_x: i32,
    pub abs_y: i32,
    pub abs_w: i32,
    pub abs_h: i32,
}

pub(in crate::ports::android) struct Pane {
    pub id: EltId,
    pub host: GlobalRef,
    pub weight: f64,
    pub hidden: bool,
    pub has_rect: bool,
    pub rect_x: i32,
    pub rect_y: i32,
    pub rect_w: i32,
    pub rect_h: i32,
    pub local_x: i32,
    pub local_y: i32,
    pub local_w: i32,
    pub local_h: i32,
    pub has_abs_origin: bool,
    pub abs_origin_x: i32,
    pub abs_origin_y: i32,
    pub core_pane_w: i32,
    pub core_pane_h: i32,
    pub children: Vec<PaneChild>,
}

pub(in crate::ports::android) struct TouchState {
    active_divider: i32,
    down_x: f32,
    down_y: f32,
    initial_pane_ids: Vec<EltId>,
    initial_widths: Vec<f32>,
}

pub(in crate::ports::android) struct State {
    pub root: GlobalRef,
    pub width_px: i32,
    pub height_px: i32,
    pub horizontal: bool,
    pub positioned: bool,
    pub dragged: bool,
    pub applied_positions: Vec<f64>,
    pub panes: Vec<Pane>,
    pub owner_of: HashMap<EltId, EltId>,
    pub pane_of: HashMap<EltId, EltId>,
    pub dividers: Vec<GlobalRef>,
    pub touch: TouchState,
}

impl Default for TouchState {
    fn default() -> Self {
        Self {
            active_divider: -1,
            down_x: 0.0,
            down_y: 0.0,
            initial_pane_ids: Vec::new(),
            initial_widths: Vec::new(),
        }
    }
}

impl State {
    fn divider_gap(&self, density: f32) -> f32 {
        (4.0 * density).round().max(1.0)
    }

    fn divider_line(&self, density: f32) -> f32 {
        (1.0 * density).round().max(1.0)
    }

    fn min_pane_px(&self, density: f32) -> f32 {
        (8.0 * density).round().max(1.0)
    }

    fn hit_slop(&self, density: f32) -> f32 {
        (8.0 * density).max(1.0)
    }

    fn axis_length(&self) -> f32 {
        if self.horizontal {
            self.width_px as f32
        } else {
            self.height_px as f32
        }
    }

    fn visible_indices(&self) -> Vec<usize> {
        self.panes
            .iter()
            .enumerate()
            .filter_map(|(i, pane)| (!pane.hidden).then_some(i))
            .collect()
    }

    fn all_visible_have_rects(&self) -> bool {
        let visible = self.visible_indices();
        if visible.is_empty() {
            return false;
        }
        visible.iter().all(|&i| self.panes[i].has_rect)
    }

    fn mean_weight(&self) -> f64 {
        if self.panes.is_empty() {
            return 0.0;
        }
        let sum: f64 = self.panes.iter().map(|pane| pane.weight.max(0.1)).sum();
        sum / self.panes.len() as f64
    }


    fn visible_rect_span_matches(&self, axis: f32, tolerance: f32) -> bool {
        let visible = self.visible_indices();
        if visible.len() < 2 {
            return false;
        }
        let mut start = i32::MAX;
        let mut end = i32::MIN;
        for &i in &visible {
            let pane = &self.panes[i];
            if !pane.has_rect {
                return false;
            }
            let a = if self.horizontal { pane.rect_x } else { pane.rect_y };
            let b = a + if self.horizontal { pane.rect_w } else { pane.rect_h };
            start = start.min(a);
            end = end.max(b);
        }
        let span = (end as i64 - start as i64) as f32;
        axis > 0.0 && (span - axis).abs() <= tolerance.max(0.0)
    }

    fn derive_weights_from_rects(&mut self) {
        let visible = self.visible_indices();
        let mut extent_sum = 0.0f64;
        for &i in &visible {
            let pane = &self.panes[i];
            if !pane.has_rect {
                continue;
            }
            let extent = if self.horizontal {
                pane.rect_w
            } else {
                pane.rect_h
            };
            if extent > 0 {
                extent_sum += extent as f64;
            }
        }
        if extent_sum <= 0.0 {
            return;
        }
        let has_hidden = visible.len() < self.panes.len();
        let old_visible_total: f64 = visible
            .iter()
            .map(|&i| self.panes[i].weight.max(0.1))
            .sum();
        for &i in &visible {
            let pane = &mut self.panes[i];
            if !pane.has_rect {
                continue;
            }
            let extent = if self.horizontal {
                pane.rect_w
            } else {
                pane.rect_h
            };
            if extent <= 0 {
                continue;
            }
            if has_hidden {
                let visible_total = if old_visible_total > 0.0 {
                    old_visible_total
                } else {
                    visible.len() as f64
                };
                pane.weight = (extent as f64 / extent_sum) * visible_total;
            } else {
                pane.weight = extent as f64;
            }
        }
    }

    fn current_visible_extents(&self, density: f32) -> Vec<f32> {
        let visible = self.visible_indices();
        let axis = self.axis_length();
        let gap = self.divider_gap(density);
        let available = (axis - gap * visible.len().saturating_sub(1) as f32).max(0.0);
        let total: f64 = visible
            .iter()
            .map(|&i| self.panes[i].weight.max(0.1))
            .sum();
        let mut extents = Vec::with_capacity(visible.len());
        for &i in &visible {
            let pane = &self.panes[i];
            let mut extent = if self.horizontal {
                pane.local_w as f32
            } else {
                pane.local_h as f32
            };
            if extent <= 0.0 && total > 0.0 {
                extent = (pane.weight.max(0.1) / total * available as f64) as f32;
            }
            extents.push(extent);
        }
        extents
    }

    fn divider_at(&self, density: f32, x: f32, y: f32) -> i32 {
        if self.applied_positions.is_empty() {
            return -1;
        }
        let coordinate = if self.horizontal { x } else { y };
        let hit_slop = self.hit_slop(density);
        let gap = self.divider_gap(density);
        let mut best = -1i32;
        let mut best_distance = f32::MAX;
        for (i, &pos) in self.applied_positions.iter().enumerate() {
            let pos = pos as f32;
            let start = pos - hit_slop;
            let end = pos + gap + hit_slop;
            if coordinate >= start && coordinate <= end {
                let center = pos + gap / 2.0;
                let distance = (coordinate - center).abs();
                if distance < best_distance {
                    best_distance = distance;
                    best = i as i32;
                }
            }
        }
        best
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
    let result = host.call_ui(move |env, host| {
        let root = new_object(
            env,
            "dev/rsfusion/android/host/AndroidHost$InterceptingFrameLayout",
            "(Landroid/content/Context;)V",
            &[JValue::Object(host.activity.as_obj())],
        )?;
        api::call_void(env, &root, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &root, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(1)])?;
        let touch = api::listener_touch(env, host, handle)?;
        let set_touch = call_method(
            env,
            &root,
            "dev/rsfusion/android/host/AndroidHost$InterceptingFrameLayout",
            "setForwardTouchListener",
            "(Landroid/view/View$OnTouchListener;)V",
            &[JValue::Object(&touch)],
        )?;
        ret_void(set_touch)?;
        let focus = api::listener_focus(env, host, handle)?;
        api::call_void(
            env,
            &root,
            "android/view/View",
            "setOnFocusChangeListener",
            "(Landroid/view/View$OnFocusChangeListener;)V",
            &[JValue::Object(&focus)],
        )?;
        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let params = new_object(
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
        api::add_view(env, &target, &root, Some(&params))?;
        global_ref(env, &root)
    });
    let Ok(root) = result else {
        support::log_error(&format!("splitter creation failed for handle {handle}"));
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
    backend.splitters.insert(
        id,
        State {
            root,
            width_px: 0,
            height_px: 0,
            horizontal: false,
            positioned: false,
            dragged: false,
            applied_positions: Vec::new(),
            panes: Vec::new(),
            owner_of: HashMap::new(),
            pane_of: HashMap::new(),
            dividers: Vec::new(),
            touch: TouchState::default(),
        },
    );
    true
}

pub(super) fn destroy(backend: &mut AndroidBackend, id: EltId) {
    backend.splitters.remove(&id);
}

pub(in crate::ports::android) fn set_enabled(_backend: &mut AndroidBackend, _id: EltId, _enabled: bool) {}

pub(super) fn is_ui_enabled(backend: &AndroidBackend, id: EltId) -> bool {
    backend.widget_enabled.get(&id).copied().unwrap_or(true)
}

pub(super) fn query(_what: QueryKind) -> Option<(i32, i32)> {
    None
}

pub(super) fn find_owner(backend: &AndroidBackend, widget_id: EltId) -> Option<(EltId, EltId)> {
    for (splitter_id, state) in &backend.splitters {
        if let Some(&pane_id) = state.pane_of.get(&widget_id) {
            return Some((*splitter_id, pane_id));
        }
    }
    None
}

pub(super) fn is_pane_descendant(backend: &AndroidBackend, id: EltId) -> bool {
    find_owner(backend, id).is_some()
}

pub(in crate::ports::android) fn is_direct_pane(backend: &AndroidBackend, id: EltId) -> bool {
    backend
        .splitters
        .values()
        .any(|state| state.panes.iter().any(|pane| pane.id == id))
}

pub(super) fn pane_context(backend: &AndroidBackend, widget_id: EltId) -> Option<(EltId, EltId)> {
    find_owner(backend, widget_id)
}

pub(super) fn adopt_pane(
    backend: &mut AndroidBackend,
    splitter_id: EltId,
    pane_id: EltId,
    pane_handle: u64,
) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(pane_view) = host.view_ref(pane_handle) else {
        return;
    };
    let Some(state) = backend.splitters.get(&splitter_id) else {
        return;
    };
    if state.panes.iter().any(|pane| pane.id == pane_id) {
        return;
    }
    let root = state.root.clone();
    let mean = state.mean_weight();
    let pane_view_for_ui = pane_view.clone();
    let result = host.call_ui(move |env, host| {
        let pane_host = api::new_view(env, "android/widget/FrameLayout", host)?;
        api::call_void(env, &pane_host, "android/view/ViewGroup", "setClipChildren", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &pane_host, "android/view/ViewGroup", "setClipToPadding", "(Z)V", &[JValue::Bool(1)])?;
        api::call_void(env, &pane_host, "android/view/View", "setWillNotDraw", "(Z)V", &[JValue::Bool(0)])?;
        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let host_params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(III)V",
            &[JValue::Int(0), JValue::Int(0), JValue::Int(top_left)],
        )?;
        api::add_view(env, &root, &pane_host, Some(&host_params))?;
        api::remove_from_parent(env, &pane_view_for_ui)?;
        let fill = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(II)V",
            &[JValue::Int(-1), JValue::Int(-1)],
        )?;
        api::add_view(env, &pane_host, &pane_view_for_ui, Some(&fill))?;
        let host_global = global_ref(env, &pane_host)?;
        Ok(host_global)
    });
    let Ok(pane_host) = result else {
        support::log_error("splitter pane host creation failed");
        return;
    };
    let Some(state) = backend.splitters.get_mut(&splitter_id) else {
        return;
    };
    let weight = if mean > 0.0 { mean } else { 1.0 };
    state.panes.push(Pane {
        id: pane_id,
        host: pane_host,
        weight,
        hidden: false,
        has_rect: false,
        rect_x: 0,
        rect_y: 0,
        rect_w: 0,
        rect_h: 0,
        local_x: 0,
        local_y: 0,
        local_w: 0,
        local_h: 0,
        has_abs_origin: false,
        abs_origin_x: 0,
        abs_origin_y: 0,
        core_pane_w: 0,
        core_pane_h: 0,
        children: vec![PaneChild {
            id: pane_id,
            view: pane_view,
            fill_host: true,
            has_geometry: false,
            abs_x: 0,
            abs_y: 0,
            abs_w: 0,
            abs_h: 0,
        }],
    });
    state.owner_of.insert(pane_id, splitter_id);
    state.pane_of.insert(pane_id, pane_id);
    if state.positioned {
        reapply(backend, splitter_id);
    }
}

pub(super) fn adopt_pane_child(
    backend: &mut AndroidBackend,
    splitter_id: EltId,
    pane_id: EltId,
    child_id: EltId,
    child_handle: u64,
) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let Some(child_view) = host.view_ref(child_handle) else {
        return;
    };
    let pane_host = backend
        .splitters
        .get(&splitter_id)
        .and_then(|state| state.panes.iter().find(|pane| pane.id == pane_id))
        .map(|pane| pane.host.clone());
    let Some(pane_host) = pane_host else {
        return;
    };
    let child_view_clone = child_view.clone();
    let result = host.call_ui(move |env, _host| {
        api::remove_from_parent(env, &child_view_clone)?;
        let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
        let params = new_object(
            env,
            "android/widget/FrameLayout$LayoutParams",
            "(III)V",
            &[JValue::Int(0), JValue::Int(0), JValue::Int(top_left)],
        )?;
        api::add_view(env, &pane_host, &child_view_clone, Some(&params))
    });
    if result.is_err() {
        support::log_error("splitter pane child attach failed");
        return;
    }
    let Some(state) = backend.splitters.get_mut(&splitter_id) else {
        return;
    };
    if let Some(pane) = state.panes.iter_mut().find(|pane| pane.id == pane_id) {
        if !pane.children.iter().any(|child| child.id == child_id) {
            pane.children.push(PaneChild {
                id: child_id,
                view: child_view,
                fill_host: false,
                has_geometry: false,
                abs_x: 0,
                abs_y: 0,
                abs_w: 0,
                abs_h: 0,
            });
        }
    }
    state.owner_of.insert(child_id, splitter_id);
    state.pane_of.insert(child_id, pane_id);
}

pub(super) fn remove_child(backend: &mut AndroidBackend, child_id: EltId) -> bool {
    let Some((splitter_id, pane_id)) = find_owner(backend, child_id) else {
        return false;
    };
    let Some(state) = backend.splitters.get_mut(&splitter_id) else {
        return false;
    };
    let direct_pane = state.panes.iter().any(|pane| pane.id == child_id);
    if direct_pane {
        // Removing a direct pane clears its whole PaneHost.
        let removed_pane = {
            let pos = state.panes.iter().position(|pane| pane.id == child_id);
            pos.map(|pos| state.panes.remove(pos))
        };
        if let Some(pane) = removed_pane {
            if let Some(host) = backend.host.clone() {
                let host_view = pane.host.clone();
                let _ = host.post_ui(move |env, _host| {
                    let _ = api::remove_from_parent(env, &host_view);
                    Ok(())
                });
            }
            // Drop mappings for the removed pane and its descendants.
            let ids: Vec<EltId> = state
                .pane_of
                .iter()
                .filter_map(|(id, p)| (*p == child_id).then_some(*id))
                .collect();
            for id in ids {
                state.pane_of.remove(&id);
                state.owner_of.remove(&id);
            }
            state.pane_of.remove(&child_id);
            state.owner_of.remove(&child_id);
            if state.positioned {
                reapply(backend, splitter_id);
            }
            return true;
        }
        return false;
    }
    if let Some(pane) = state.panes.iter_mut().find(|pane| pane.id == pane_id) {
        if let Some(pos) = pane.children.iter().position(|child| child.id == child_id) {
            let child = pane.children.remove(pos);
            if let Some(host) = backend.host.clone() {
                let view = child.view;
                let _ = host.post_ui(move |env, _host| {
                    let _ = api::remove_from_parent(env, &view);
                    Ok(())
                });
            }
        }
    }
    state.pane_of.remove(&child_id);
    state.owner_of.remove(&child_id);
    true
}

pub(super) fn apply_geometry(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    rect: crate::types::Rect,
) -> bool {
    let Some(host) = backend.host.clone() else {
        return false;
    };
    let density = backend.density;
    let (x, y, width, height) = support::rect_to_px(rect, density);
    if let Some((owner, _pane)) = find_owner(backend, id) {
        let handled = apply_child_geometry_to(backend, owner, id, handle, rect);
        if let Some(state) = backend.splitters.get_mut(&id) {
            state.width_px = width.max(0);
            state.height_px = height.max(0);
            reapply(backend, id);
        }
        return handled;
    }
    let Some(state) = backend.splitters.get_mut(&id) else {
        return false;
    };
    state.width_px = width.max(0);
    state.height_px = height.max(0);
    if let Err(err) = host.set_geometry_px(handle, x, y, width, height) {
        support::log_error(&format!("splitter setGeometryPx failed: {err}"));
    }
    reapply(backend, id);
    true
}

pub(super) fn apply_child_geometry(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    rect: crate::types::Rect,
) -> bool {
    let Some((owner, _pane)) = find_owner(backend, id) else {
        return false;
    };
    apply_child_geometry_to(backend, owner, id, handle, rect)
}

fn apply_child_geometry_to(
    backend: &mut AndroidBackend,
    splitter_id: EltId,
    id: EltId,
    _handle: u64,
    rect: crate::types::Rect,
) -> bool {
    let density = backend.density;
    let (x, y, width, height) = support::rect_to_px(rect, density);
    let width = width.max(0);
    let height = height.max(0);
    let Some(state) = backend.splitters.get_mut(&splitter_id) else {
        return false;
    };
    if let Some(pane) = state.panes.iter_mut().find(|pane| pane.id == id) {
        pane.has_rect = true;
        pane.rect_x = x;
        pane.rect_y = y;
        pane.rect_w = width;
        pane.rect_h = height;
        pane.has_abs_origin = true;
        pane.abs_origin_x = x;
        pane.abs_origin_y = y;
        pane.core_pane_w = width;
        pane.core_pane_h = height;
        let all_match = state.all_visible_have_rects();
        if !state.positioned {
            if all_match {
                state.derive_weights_from_rects();
                state.positioned = true;
                state.dragged = false;
                state.applied_positions.clear();
            }
        } else if !state.dragged && all_match {
            let axis = state.axis_length();
            let tolerance = density.max(1.0);
            if state.visible_rect_span_matches(axis, tolerance) {
                state.derive_weights_from_rects();
            }
        }
        reapply(backend, splitter_id);
        return true;
    }
    let Some(pane_id) = state.pane_of.get(&id).copied() else {
        return false;
    };
    if let Some(pane) = state.panes.iter_mut().find(|pane| pane.id == pane_id) {
        if let Some(child) = pane.children.iter_mut().find(|child| child.id == id) {
            child.has_geometry = true;
            child.abs_x = x;
            child.abs_y = y;
            child.abs_w = width;
            child.abs_h = height;
        }
    }
    reapply(backend, splitter_id);
    true
}

pub(in crate::ports::android) fn set_pane_visible_for(backend: &mut AndroidBackend, pane_id: EltId, visible: bool) -> bool {
    let Some(splitter_id) = backend
        .splitters
        .iter()
        .find_map(|(id, state)| state.panes.iter().any(|pane| pane.id == pane_id).then_some(*id))
    else {
        return false;
    };
    let Some(state) = backend.splitters.get_mut(&splitter_id) else {
        return false;
    };
    let Some(pane) = state.panes.iter_mut().find(|pane| pane.id == pane_id) else {
        return false;
    };
    pane.hidden = !visible;
    let host_view = pane.host.clone();
    if let Some(host) = backend.host.clone() {
        let _ = host.post_ui(move |env, _host| {
            api::set_visibility(
                env,
                &host_view,
                if visible {
                    api::VIEW_VISIBLE
                } else {
                    api::VIEW_INVISIBLE
                },
            )?;
            Ok(())
        });
    }
    reapply(backend, splitter_id);
    true
}

pub(super) fn set_horizontal(backend: &mut AndroidBackend, id: EltId, horizontal: bool) {
    let Some(state) = backend.splitters.get_mut(&id) else {
        return;
    };
    state.horizontal = horizontal;
    state.positioned = false;
    state.dragged = false;
    state.applied_positions.clear();
    for pane in &mut state.panes {
        pane.has_rect = false;
    }
    reapply(backend, id);
}

fn map_span(start: i32, size: i32, old_extent: i32, new_extent: i32) -> (i32, i32) {
    if old_extent <= 0 || new_extent <= 0 {
        return (start.max(0), size.max(0));
    }
    let old_end = start + size;
    let left = start;
    let right = old_extent - old_end;
    let tol = 2;
    let full_span = left >= -tol && right >= -tol && left <= tol && right <= tol;
    let margin_sum = if left >= 0 && right >= 0 {
        left as i64 + right as i64
    } else {
        i64::MAX
    };
    let margin_span = left >= 0
        && right >= 0
        && margin_sum <= (2 * tol).max(old_extent / 4) as i64
        && (size as i64) * 4 >= (old_extent as i64) * 3;
    if full_span || margin_span {
        let l = left.max(0);
        let r = right.max(0);
        let new_start = new_extent.min(l);
        return (new_start, (new_extent - l - r).max(0));
    }
    if size <= 0 {
        return (0, 0);
    }
    let centered = left >= 0 && right >= 0 && (left - right).abs() <= tol;
    if centered {
        let new_size = size.min(new_extent);
        return (((new_extent - new_size) / 2).max(0), new_size);
    }
    if left <= right {
        let anchor = left.clamp(0, new_extent);
        return (anchor, size.min((new_extent - anchor).max(0)));
    }
    let anchor = right.clamp(0, new_extent);
    let new_size = size.min((new_extent - anchor).max(0));
    (((new_extent - anchor - new_size).max(0)), new_size)
}

fn apply_child_local(pane: &Pane, child: &PaneChild) -> Option<(i32, i32, i32, i32)> {
    if child.fill_host {
        return Some((0, 0, pane.local_w.max(0), pane.local_h.max(0)));
    }
    if !pane.has_abs_origin || !child.has_geometry {
        return None;
    }
    let mut left = child.abs_x - pane.abs_origin_x;
    let mut top = child.abs_y - pane.abs_origin_y;
    let mut width = child.abs_w.max(0);
    let mut height = child.abs_h.max(0);
    let host_w = pane.local_w;
    let host_h = pane.local_h;
    if host_w > 0 && pane.core_pane_w > 0 && host_w != pane.core_pane_w {
        let (nl, nw) = map_span(left, width, pane.core_pane_w, host_w);
        left = nl;
        width = nw;
    }
    if host_h > 0 && pane.core_pane_h > 0 && host_h != pane.core_pane_h {
        let (nt, nh) = map_span(top, height, pane.core_pane_h, host_h);
        top = nt;
        height = nh;
    }
    Some((left, top, width.max(0), height.max(0)))
}

fn ensure_dividers(backend: &mut AndroidBackend, splitter_id: EltId, needed: usize) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let theme = host.android_theme.clone();
    let Some(state) = backend.splitters.get(&splitter_id) else {
        return;
    };
    if state.dividers.len() >= needed {
        return;
    }
    let root = state.root.clone();
    let missing = needed - state.dividers.len();
    let result = host.call_ui(move |env, host| {
        let mut created = Vec::new();
        for _ in 0..missing {
            let line = api::new_view(env, "android/view/View", host)?;
            api::set_background_color(env, &line, theme.border)?;
            let top_left = api::gravity(env, "TOP") | api::gravity(env, "LEFT");
            let params = new_object(
                env,
                "android/widget/FrameLayout$LayoutParams",
                "(III)V",
                &[JValue::Int(0), JValue::Int(0), JValue::Int(top_left)],
            )?;
            api::add_view(env, &root, &line, Some(&params))?;
            created.push(global_ref(env, &line)?);
        }
        Ok(created)
    });
    if let Ok(created) = result {
        if let Some(state) = backend.splitters.get_mut(&splitter_id) {
            state.dividers.extend(created);
        }
    }
}

fn apply_frames(backend: &mut AndroidBackend, splitter_id: EltId) {
    let Some(host) = backend.host.clone() else {
        return;
    };
    let density = backend.density;
    let splitter_handle = backend.id_to_handle.get(&splitter_id).copied().unwrap_or(0);
    let focus_inside = bridge::focus_within(&host, splitter_handle)
        || bridge::pending_focus_within(&host, splitter_handle);
    let Some(state) = backend.splitters.get(&splitter_id) else {
        return;
    };
    struct PaneUpdate {
        host: GlobalRef,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        visible: bool,
    }
    struct ChildUpdate {
        id: EltId,
        view: GlobalRef,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    }
    struct DividerUpdate {
        view: GlobalRef,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        visible: bool,
    }
    let mut pane_updates = Vec::new();
    let mut child_updates = Vec::new();
    for pane in &state.panes {
        let visible = !pane.hidden;
        pane_updates.push(PaneUpdate {
            host: pane.host.clone(),
            x: pane.local_x,
            y: pane.local_y,
            w: pane.local_w.max(0),
            h: pane.local_h.max(0),
            visible,
        });
        for child in &pane.children {
            if let Some((x, y, w, h)) = apply_child_local(pane, child) {
                child_updates.push(ChildUpdate {
                    id: child.id,
                    view: child.view.clone(),
                    x,
                    y,
                    w,
                    h,
                });
            }
        }
    }
    let gap = state.divider_gap(density);
    let line = state.divider_line(density);
    let hit_slop = state.hit_slop(density);
    let line_offset = ((gap - line) / 2.0).max(0.0);
    let mut intercept_rects: Vec<i32> = Vec::new();
    for &position in &state.applied_positions {
        let start = (position as f32 - hit_slop).floor() as i32;
        let end = (position as f32 + gap + hit_slop).ceil() as i32;
        if state.horizontal {
            intercept_rects.extend_from_slice(&[start, 0, end, state.height_px]);
        } else {
            intercept_rects.extend_from_slice(&[0, start, state.width_px, end]);
        }
    }
    let root_view = state.root.clone();
    let mut divider_updates = Vec::new();
    for (index, divider) in state.dividers.iter().enumerate() {
        if let Some(&position) = state.applied_positions.get(index) {
            let p = (position as f32 + line_offset).round() as i32;
            let (x, y, w, h) = if state.horizontal {
                (p, 0, line.round() as i32, state.height_px)
            } else {
                (0, p, state.width_px, line.round() as i32)
            };
            divider_updates.push(DividerUpdate {
                view: divider.clone(),
                x,
                y,
                w,
                h,
                visible: true,
            });
        } else {
            divider_updates.push(DividerUpdate {
                view: divider.clone(),
                x: 0,
                y: 0,
                w: 0,
                h: 0,
                visible: false,
            });
        }
    }
    let ui_child_updates: Vec<(GlobalRef, i32, i32, i32, i32)> = child_updates
        .iter()
        .map(|child| (child.view.clone(), child.x, child.y, child.w, child.h))
        .collect();
    let _ = host.post_ui(move |env, _host| {
        let rects_arr = int_array(env, &intercept_rects)?;
        api::call_void(
            env,
            &root_view,
            "dev/rsfusion/android/host/AndroidHost$InterceptingFrameLayout",
            "setInterceptRects",
            "([I)V",
            &[JValue::Object(&rects_arr)],
        )?;
        for pane in &pane_updates {
            api::set_geometry_in_parent(env, &pane.host, pane.x, pane.y, pane.w, pane.h)?;
            api::set_visibility(
                env,
                &pane.host,
                if pane.visible {
                    api::VIEW_VISIBLE
                } else {
                    api::VIEW_INVISIBLE
                },
            )?;
        }
        for (view, x, y, w, h) in &ui_child_updates {
            api::set_geometry_in_parent(env, view, *x, *y, *w, *h)?;
        }
        for divider in &divider_updates {
            if divider.visible {
                api::set_geometry_in_parent(env, &divider.view, divider.x, divider.y, divider.w, divider.h)?;
                api::set_visibility(env, &divider.view, api::VIEW_VISIBLE)?;
                api::call_void(
                    env,
                    &divider.view,
                    "android/view/View",
                    "bringToFront",
                    "()V",
                    &[],
                )?;
            } else {
                api::set_visibility(env, &divider.view, api::VIEW_INVISIBLE)?;
            }
        }
        if focus_inside {
            _host.request_focus_check(env);
        }
        Ok(())
    });
    for child in &child_updates {
        super::update_child_logical_size(backend, child.id, child.w, child.h, density);
        match backend.kinds.get(&child.id).copied() {
            Some(WidgetKind::Table) => {
                let changed = if let Some(state) = backend.tables.get_mut(&child.id) {
                    let changed = state.base.width != child.w || state.base.height != child.h;
                    state.base.width = child.w.max(0);
                    state.base.height = child.h.max(0);
                    changed
                } else {
                    false
                };
                if changed {
                    super::table::resize(backend, child.id);
                }
            }
            Some(WidgetKind::Tree) => {
                let changed = if let Some(state) = backend.trees.get_mut(&child.id) {
                    let changed = state.base.width != child.w || state.base.height != child.h;
                    state.base.width = child.w.max(0);
                    state.base.height = child.h.max(0);
                    changed
                } else {
                    false
                };
                if changed {
                    super::tree::resize(backend, child.id);
                }
            }
            Some(WidgetKind::Splitter) => {
                let changed = if let Some(state) = backend.splitters.get_mut(&child.id) {
                    let changed = state.width_px != child.w || state.height_px != child.h;
                    state.width_px = child.w.max(0);
                    state.height_px = child.h.max(0);
                    changed
                } else {
                    false
                };
                if changed {
                    reapply(backend, child.id);
                }
            }
            _ => {}
        }
    }
}

fn reapply(backend: &mut AndroidBackend, splitter_id: EltId) {
    let density = backend.density;
    let Some(state) = backend.splitters.get(&splitter_id) else {
        return;
    };
    let axis = state.axis_length();
    let visible = state.visible_indices();
    let gap = state.divider_gap(density);
    if visible.is_empty() {
        if let Some(state) = backend.splitters.get_mut(&splitter_id) {
            state.applied_positions.clear();
        }
        apply_frames(backend, splitter_id);
        return;
    }
    if axis <= 0.0 {
        return;
    }
    let needs_position = {
        let state = backend.splitters.get(&splitter_id).unwrap();
        !state.positioned
    };
    if needs_position {
        let ready = backend
            .splitters
            .get(&splitter_id)
            .is_some_and(|s| s.all_visible_have_rects());
        if !ready {
            return;
        }
        if let Some(state) = backend.splitters.get_mut(&splitter_id) {
            state.derive_weights_from_rects();
            state.positioned = true;
        }
    }
    let visible_count = backend
        .splitters
        .get(&splitter_id)
        .unwrap()
        .visible_indices()
        .len();
    if visible_count == 1 {
        let width = backend.splitters.get(&splitter_id).unwrap().width_px;
        let height = backend.splitters.get(&splitter_id).unwrap().height_px;
        if let Some(state) = backend.splitters.get_mut(&splitter_id) {
            let pane_idx = state.visible_indices()[0];
            state.panes[pane_idx].local_x = 0;
            state.panes[pane_idx].local_y = 0;
            state.panes[pane_idx].local_w = width;
            state.panes[pane_idx].local_h = height;
            state.applied_positions.clear();
        }
        apply_frames(backend, splitter_id);
        return;
    }
    let some_state = backend.splitters.get(&splitter_id);
    let Some(state) = some_state else {
        return;
    };
    let available = (axis - gap * visible.len().saturating_sub(1) as f32).max(0.0);
    let total: f64 = visible
        .iter()
        .map(|&i| state.panes[i].weight.max(0.1))
        .sum();
    if total <= 0.0 {
        return;
    }
    let mut positions = vec![0.0f64; visible.len().saturating_sub(1)];
    let mut cursor = 0.0f32;
    let mut frames = Vec::new();
    for (vi, &pane_idx) in visible.iter().enumerate() {
        let pane = &state.panes[pane_idx];
        let mut width = (pane.weight.max(0.1) / total * available as f64) as f32;
        let last = vi == visible.len() - 1;
        if last {
            width = (axis - cursor).max(0.0);
        }
        let (left, top, w, h) = if state.horizontal {
            (cursor, 0.0f32, width, state.height_px as f32)
        } else {
            (0.0f32, cursor, state.width_px as f32, width)
        };
        frames.push((
            pane_idx,
            left.round() as i32,
            top.round() as i32,
            w.round().max(0.0) as i32,
            h.round().max(0.0) as i32,
        ));
        cursor += width;
        if !last {
            positions[vi] = cursor as f64;
            cursor += gap;
        }
    }
    let positions_len = positions.len();
    if let Some(state) = backend.splitters.get_mut(&splitter_id) {
        for (pane_idx, x, y, w, h) in frames {
            let pane = &mut state.panes[pane_idx];
            pane.local_x = x;
            pane.local_y = y;
            pane.local_w = w;
            pane.local_h = h;
        }
        state.applied_positions = positions;
    }
    ensure_dividers(backend, splitter_id, positions_len);
    apply_frames(backend, splitter_id);
}

fn drag_divider(backend: &mut AndroidBackend, splitter_id: EltId, delta: f32) {
    let density = backend.density;
    let Some(state) = backend.splitters.get_mut(&splitter_id) else {
        return;
    };
    let active = state.touch.active_divider;
    if active < 0 {
        return;
    }
    let active = active as usize;
    if active + 1 >= state.touch.initial_widths.len() {
        return;
    }
    let visible = state.visible_indices();
    if visible.len() != state.touch.initial_pane_ids.len() {
        return;
    }
    for (i, &pane_idx) in visible.iter().enumerate() {
        if state.panes[pane_idx].id != state.touch.initial_pane_ids[i] {
            return;
        }
    }
    let left = state.touch.initial_widths[active];
    let right = state.touch.initial_widths[active + 1];
    let pair = left + right;
    let min_pane = state.min_pane_px(density);
    if pair <= 2.0 * min_pane {
        return;
    }
    let new_left = (left + delta).max(min_pane).min(pair - min_pane);
    let new_right = pair - new_left;
    let mut widths = state.touch.initial_widths.clone();
    widths[active] = new_left;
    widths[active + 1] = new_right;
    let mut visible_total = 0.0f64;
    let mut initial_total = 0.0f64;
    for (i, &pane_idx) in visible.iter().enumerate() {
        visible_total += state.panes[pane_idx].weight.max(0.1);
        initial_total += widths[i].max(0.0) as f64;
    }
    let scale = if initial_total > 0.0 {
        visible_total / initial_total
    } else {
        1.0
    };
    for (i, &pane_idx) in visible.iter().enumerate() {
        if widths[i] > 0.0 {
            state.panes[pane_idx].weight = widths[i] as f64 * scale;
        }
    }
    state.positioned = true;
    state.dragged = true;
    reapply(backend, splitter_id);
}

pub(in crate::ports::android) fn handle_touch(
    backend: &mut AndroidBackend,
    id: EltId,
    action: i32,
    x: f64,
    y: f64,
) {
    let density = backend.density;
    let x = x as f32;
    let y = y as f32;
    if !is_ui_enabled(backend, id) {
        return;
    }
    match action {
        0 => {
            let divider = backend
                .splitters
                .get(&id)
                .map(|state| state.divider_at(density, x, y))
                .unwrap_or(-1);
            let Some(state) = backend.splitters.get_mut(&id) else {
                return;
            };
            state.touch.active_divider = -1;
            state.touch.initial_pane_ids.clear();
            state.touch.initial_widths.clear();
            if divider < 0 {
                return;
            }
            let visible = state.visible_indices();
            if visible.len() < 2 || divider as usize + 1 >= visible.len() {
                return;
            }
            state.touch.initial_pane_ids = visible.iter().map(|&i| state.panes[i].id).collect();
            state.touch.initial_widths = state.current_visible_extents(density);
            state.touch.active_divider = divider;
            state.touch.down_x = x;
            state.touch.down_y = y;
        }
        2 => {
            let (active, delta) = {
                let Some(state) = backend.splitters.get(&id) else {
                    return;
                };
                if state.touch.active_divider < 0 {
                    return;
                }
                let delta = if state.horizontal {
                    x - state.touch.down_x
                } else {
                    y - state.touch.down_y
                };
                (state.touch.active_divider, delta)
            };
            if active >= 0 {
                drag_divider(backend, id, delta);
            }
        }
        1 | 3 => {
            if let Some(state) = backend.splitters.get_mut(&id) {
                state.touch.active_divider = -1;
                state.touch.initial_pane_ids.clear();
                state.touch.initial_widths.clear();
            }
        }
        _ => {}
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
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            set_horizontal(backend, id, *horizontal);
            true
        }
        (PropKind::FgColor, PropValue::Color(_)) => true,
        (PropKind::BgColor, PropValue::Color(color)) => {
            let Some(host) = backend.host.clone() else {
                return false;
            };
            let (r, g, b, inherit) = support::split_color(*color);
            let argb = api::argb_rgb(r, g, b);
            let Some(state) = backend.splitters.get_mut(&id) else {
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
            let _ = handle;
            true
        }
        _ => false,
    }
}
