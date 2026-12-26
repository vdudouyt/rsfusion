//! `<Splitter>` — a custom GTK3 container supporting arbitrary N panes.
//!
//! Every direct logical child of a `<Splitter>` is wrapped in a pane-owned
//! `RsfFixed` host. The pane root and all of its logical descendants are
//! reparented under that host, so dragging a divider or resizing the window
//! moves/resizes the whole subtree. Descendants keep their core-relative
//! layout rectangles and are proportionally re-flowed when the host allocation
//! changes (tables refit their columns, nested splitters re-allocate theirs,
//! and so on). Hidden panes keep their weight so showing them again restores
//! the divider positions.

use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, Rect};
use std::collections::{HashMap, HashSet};

const EPSILON: i32 = 1;

#[derive(Default)]
pub(crate) struct SplitterState {
    pub horizontal: bool,
    /// Direct logical children in creation/layout order.
    pub panes: Vec<EltId>,
    /// Whether the layout rectangles have been converted into weights.
    pub positioned: bool,
    /// Relative share of each pane, remembered for hidden panes as well.
    pub weights: HashMap<EltId, f64>,
    /// Panes hidden through `Visible = false` or a conditional.
    pub hidden: HashSet<EltId>,
}

#[derive(Default)]
pub(crate) struct SplitterSupport {
    pub states: HashMap<EltId, SplitterState>,
    /// Reverse lookup: a pane root -> the splitter that adopted it.
    pub pane_parent: HashMap<EltId, EltId>,
    /// Pane root -> its owned RsfFixed host (the child of the splitter box).
    pub pane_hosts: HashMap<EltId, *mut GtkWidget>,
    /// Every widget inside a pane subtree (including the pane root) -> the
    /// direct pane root that owns its host.
    pub pane_of: HashMap<EltId, EltId>,
    /// Logical parent of each widget, used to find the nearest pane owner for
    /// dynamically created descendants.
    pub logical_parent: HashMap<EltId, EltId>,
    /// Core layout coordinates relative to the pane root origin.
    pub rel_rects: HashMap<EltId, Rect>,
    /// Last absolute core rectangle received for each pane root.
    pub pane_core_rects: HashMap<EltId, Rect>,
    /// Current native allocation of each pane host.
    pub host_sizes: HashMap<EltId, (i32, i32)>,
}

pub(crate) unsafe fn create(
    backend: &mut Gtk3Backend,
    _self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let box_ = rsf_splitter_new();
    rsf_splitter_set_orientation(box_, 0);
    backend.splitter.states.insert(id, SplitterState::default());
    box_
}

pub(crate) fn record_logical_parent(backend: &mut Gtk3Backend, child: EltId, parent: EltId) {
    backend.splitter.logical_parent.insert(child, parent);
}

fn visible_panes(state: &SplitterState) -> Vec<EltId> {
    state
        .panes
        .iter()
        .copied()
        .filter(|pane| !state.hidden.contains(pane))
        .collect()
}

fn mean_weight(state: &SplitterState) -> f64 {
    if state.weights.is_empty() {
        return 1.0;
    }
    let total: f64 = state.weights.values().sum();
    (total / state.weights.len() as f64).max(1.0)
}

pub(crate) unsafe fn adopt(
    backend: &mut Gtk3Backend,
    splitter: EltId,
    child: EltId,
    child_widget: *mut GtkWidget,
) -> bool {
    if backend.splitter.pane_parent.contains_key(&child) {
        return true;
    }
    let Some(&box_) = backend.widgets.get(&splitter) else {
        return false;
    };
    if box_.is_null() || !backend.splitter.states.contains_key(&splitter) {
        return false;
    }
    // Every direct child of a splitter becomes a pane; there is no two-pane
    // limit.
    let host = rsf_fixed_new();
    if host.is_null() {
        return false;
    }
    let parent = gtk_widget_get_parent(child_widget);
    if parent != host {
        rsf_gtk_reparent_fixed(parent, host, child_widget);
    }
    rsf_splitter_add_pane(box_, host);
    let weight = {
        let Some(state) = backend.splitter.states.get(&splitter) else {
            gtk_widget_destroy(host);
            return false;
        };
        mean_weight(state)
    };
    if let Some(state) = backend.splitter.states.get_mut(&splitter) {
        state.panes.push(child);
        state.hidden.remove(&child);
        state.weights.insert(child, weight);
    }
    backend.splitter.pane_parent.insert(child, splitter);
    backend.splitter.pane_hosts.insert(child, host);
    backend.splitter.pane_of.insert(child, child);
    backend.splitter.rel_rects.remove(&child);
    backend.splitter.pane_core_rects.remove(&child);
    rsf_splitter_set_weight(box_, host, weight);
    let self_ptr = backend as *mut Gtk3Backend;
    callbacks::connect_splitter_pane_host(host, self_ptr, child);
    true
}

pub(crate) fn is_pane(backend: &Gtk3Backend, id: EltId) -> bool {
    backend.splitter.pane_parent.contains_key(&id)
}

/// Identify the pane host that should own a newly created widget whose logical
/// parent is `parent`. Walks ancestors until it finds a widget that is itself
/// a direct splitter pane.
pub(crate) fn pane_owner_for(backend: &Gtk3Backend, parent: EltId) -> Option<EltId> {
    let mut current = Some(parent);
    while let Some(id) = current {
        if let Some(&pane) = backend.splitter.pane_of.get(&id) {
            if backend.splitter.pane_hosts.contains_key(&pane) {
                return Some(pane);
            }
        }
        current = backend.splitter.logical_parent.get(&id).copied();
    }
    None
}

pub(crate) unsafe fn attach_descendant(
    backend: &mut Gtk3Backend,
    widget_id: EltId,
    pane: EltId,
    widget: *mut GtkWidget,
) -> bool {
    let Some(&host) = backend.splitter.pane_hosts.get(&pane) else {
        return false;
    };
    if host.is_null() {
        return false;
    }
    let parent = gtk_widget_get_parent(widget);
    if parent != host {
        rsf_gtk_reparent_fixed(parent, host, widget);
    }
    backend.splitter.pane_of.insert(widget_id, pane);
    backend.splitter.rel_rects.remove(&widget_id);
    true
}

/// Collect every logical descendant of `id` (excluding `id` itself).
fn logical_descendants(backend: &Gtk3Backend, id: EltId) -> Vec<EltId> {
    let mut children: HashMap<EltId, Vec<EltId>> = HashMap::new();
    for (&child, &parent) in &backend.splitter.logical_parent {
        children.entry(parent).or_default().push(child);
    }
    let mut out = Vec::new();
    let mut stack = vec![id];
    while let Some(current) = stack.pop() {
        if let Some(kids) = children.get(&current) {
            for &kid in kids {
                out.push(kid);
                stack.push(kid);
            }
        }
    }
    out
}

/// All native widgets under `splitter` that GTK frees when the splitter box is
/// destroyed. The caller forgets their raw pointers before destruction.
pub(crate) fn owned_widgets(backend: &Gtk3Backend, splitter: EltId) -> Vec<EltId> {
    logical_descendants(backend, splitter)
}

/// Remove splitter bookkeeping for the entire subtree rooted at `root` without
/// touching GTK widgets (used when GTK is about to destroy the native tree).
pub(crate) fn cleanup_subtree_maps(backend: &mut Gtk3Backend, root: EltId) {
    let descendants = logical_descendants(backend, root);
    let mut all = descendants.clone();
    all.push(root);
    for id in &all {
        backend.splitter.logical_parent.remove(id);
        backend.splitter.rel_rects.remove(id);
        backend.splitter.pane_core_rects.remove(id);
        backend.splitter.host_sizes.remove(id);
        if let Some(splitter) = backend.splitter.pane_parent.remove(id) {
            if let Some(state) = backend.splitter.states.get_mut(&splitter) {
                state.panes.retain(|&pane| pane != *id);
                state.weights.remove(id);
                state.hidden.remove(id);
            }
        }
        backend.splitter.pane_hosts.remove(id);
        backend.splitter.pane_of.remove(id);
        backend.splitter.states.remove(id);
    }
}

pub(crate) fn forget(backend: &mut Gtk3Backend, id: EltId) {
    // A splitter widget itself: its box destruction will free every host and
    // pane underneath it, so just drop all bookkeeping for the subtree.
    if backend.kinds.get(&id) == Some(&crate::tree::WidgetKind::Splitter) {
        let is_pane_root = backend.splitter.pane_parent.contains_key(&id);
        if is_pane_root {
            // Fall through to pane-root handling below, which removes the
            // nested splitter from its outer splitter's host too.
        } else {
            cleanup_subtree_maps(backend, id);
            return;
        }
    }
    // If the node being destroyed is a pane root, its host wrapper (and thus
    // the whole pane subtree) is owned by the splitter and must go away too.
    let is_pane_root = backend.splitter.pane_parent.contains_key(&id);
    if is_pane_root {
        let splitter = backend.splitter.pane_parent.get(&id).copied();
        let host = backend.splitter.pane_hosts.remove(&id);
        let descendants = logical_descendants(backend, id);
        for child in &descendants {
            backend.widgets.remove(child);
        }
        backend.widgets.remove(&id);
        cleanup_subtree_maps(backend, id);
        if let (Some(splitter), Some(host)) = (splitter, host) {
            if !host.is_null() {
                unsafe {
                    if let Some(&box_) = backend.widgets.get(&splitter) {
                        if !box_.is_null() {
                            rsf_splitter_remove_pane(box_, host);
                        }
                    }
                    gtk_widget_destroy(host);
                }
            }
        }
        return;
    }
    backend.splitter.logical_parent.remove(&id);
    if let Some(pane) = backend.splitter.pane_of.remove(&id) {
        let _ = pane;
    }
    backend.splitter.rel_rects.remove(&id);
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            let panes: Vec<EltId> = match backend.splitter.states.get_mut(&id) {
                Some(state) => {
                    state.horizontal = *horizontal;
                    state.positioned = false;
                    state.weights.clear();
                    state.panes.clone()
                }
                None => return false,
            };
            rsf_splitter_set_orientation(widget, if *horizontal { 1 } else { 0 });
            for pane in panes {
                if let Some(state) = backend.splitter.states.get_mut(&id) {
                    state.weights.insert(pane, 1.0);
                }
                if let Some(&host) = backend.splitter.pane_hosts.get(&pane) {
                    if !host.is_null() {
                        rsf_splitter_set_weight(widget, host, 1.0);
                    }
                }
            }
            rsf_splitter_queue_layout(widget);
            true
        }
        _ => false,
    }
}

/// Consume a pane-root or pane-descendant window-absolute `Geometry`. Returns
/// true when `id` belongs to a splitter pane (so the caller must not write the
/// rectangle into the flat parent container).
pub(crate) unsafe fn consume_geometry(
    backend: &mut Gtk3Backend,
    id: EltId,
    rect: Rect,
) -> bool {
    // Pane root?
    if let Some(&splitter) = backend.splitter.pane_parent.get(&id) {
        if !backend.widgets.contains_key(&splitter) {
            return false;
        }
        {
            let Some(state) = backend.splitter.states.get_mut(&splitter) else {
                return false;
            };
            if !state.panes.contains(&id) || state.hidden.contains(&id) {
                return true;
            }
            backend.splitter.pane_core_rects.insert(id, rect);
        }
        let derive = {
            let state = backend.splitter.states.get(&splitter).unwrap();
            let visible = visible_panes(state);
            !state.positioned
                && visible.len() >= 2
                && visible
                    .iter()
                    .all(|pane| backend.splitter.pane_core_rects.contains_key(pane))
        };
        if derive {
            let mut set_weights = Vec::new();
            if let Some(state) = backend.splitter.states.get_mut(&splitter) {
                let horizontal = state.horizontal;
                state.positioned = true;
                let visible = visible_panes(state);
                for pane in &visible {
                    if let Some(r) = backend.splitter.pane_core_rects.get(pane).copied() {
                        let extent = if horizontal { r.width } else { r.height };
                        if extent > 0 {
                            let w = extent as f64;
                            state.weights.insert(*pane, w);
                            set_weights.push((*pane, w));
                        }
                    }
                }
            }
            if let Some(&box_) = backend.widgets.get(&splitter) {
                for (pane, weight) in set_weights {
                    if let Some(&host) = backend.splitter.pane_hosts.get(&pane) {
                        if !host.is_null() {
                            rsf_splitter_set_weight(box_, host, weight);
                        }
                    }
                }
                rsf_splitter_queue_layout(box_);
            }
        }
        // Make sure the pane root fills its host even before its host gets
        // reallocated by the splitter's own size allocation.
        if let Some(&host) = backend.splitter.pane_hosts.get(&id) {
            if !host.is_null() {
                if let Some(&(hw, hh)) = backend.splitter.host_sizes.get(&id) {
                    if hw > 0 && hh > 0 {
                        if let Some(&widget) = backend.widgets.get(&id) {
                            if !widget.is_null() {
                                rsf_fixed_place(host, widget, 0, 0, hw, hh);
                            }
                        }
                    }
                }
            }
        }
        return true;
    }

    // Descendant of some pane?
    let Some(&pane) = backend.splitter.pane_of.get(&id) else {
        return false;
    };
    let origin = backend
        .splitter
        .pane_core_rects
        .get(&pane)
        .copied()
        .unwrap_or(Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width.max(1),
            height: rect.height.max(1),
        });
    let rel = Rect {
        x: rect.x - origin.x,
        y: rect.y - origin.y,
        width: rect.width,
        height: rect.height,
    };
    backend.splitter.rel_rects.insert(id, rel);
    apply_descendant_placement(backend, pane, id);
    let _ = EPSILON;
    true
}

unsafe fn apply_descendant_placement(backend: &Gtk3Backend, pane: EltId, child: EltId) {
    let Some(&host) = backend.splitter.pane_hosts.get(&pane) else {
        return;
    };
    if host.is_null() {
        return;
    }
    let Some(&widget) = backend.widgets.get(&child) else {
        return;
    };
    if widget.is_null() {
        return;
    }
    let Some(rel) = backend.splitter.rel_rects.get(&child).copied() else {
        return;
    };
    let (hw, hh) = backend
        .splitter
        .host_sizes
        .get(&pane)
        .copied()
        .unwrap_or((0, 0));
    let (bw, bh) = backend
        .splitter
        .pane_core_rects
        .get(&pane)
        .map(|r| (r.width, r.height))
        .unwrap_or((hw, hh));
    let sx = if bw > 0 && hw > 0 {
        hw as f32 / bw as f32
    } else {
        1.0
    };
    let sy = if bh > 0 && hh > 0 {
        hh as f32 / bh as f32
    } else {
        1.0
    };
    let x = (rel.x as f32 * sx).round() as i32;
    let y = (rel.y as f32 * sy).round() as i32;
    let w = if rel.width > 0 {
        ((rel.width as f32 * sx).round() as i32).max(1)
    } else {
        0
    };
    let h = if rel.height > 0 {
        ((rel.height as f32 * sy).round() as i32).max(1)
    } else {
        0
    };
    rsf_fixed_place(host, widget, x, y, w, h);
}

pub(crate) unsafe fn on_pane_host_allocated(
    backend: &mut Gtk3Backend,
    pane: EltId,
    w: i32,
    h: i32,
) {
    if w <= 0 || h <= 0 || backend.dropping {
        return;
    }
    if backend.splitter.host_sizes.get(&pane) == Some(&(w, h)) {
        return;
    }
    backend.splitter.host_sizes.insert(pane, (w, h));
    let Some(&host) = backend.splitter.pane_hosts.get(&pane) else {
        return;
    };
    if host.is_null() {
        return;
    }
    if let Some(&root_widget) = backend.widgets.get(&pane) {
        if !root_widget.is_null() {
            rsf_fixed_place(host, root_widget, 0, 0, w, h);
        }
    }
    let children: Vec<EltId> = backend
        .splitter
        .pane_of
        .iter()
        .filter(|(_, &owner)| owner == pane)
        .map(|(&child, _)| child)
        .filter(|&child| child != pane)
        .collect();
    for child in children {
        apply_descendant_placement(backend, pane, child);
    }
}

pub(crate) unsafe fn set_pane_visible(backend: &mut Gtk3Backend, pane: EltId, visible: bool) {
    let Some(splitter) = backend.splitter.pane_parent.get(&pane).copied() else {
        return;
    };
    if let Some(state) = backend.splitter.states.get_mut(&splitter) {
        if visible {
            state.hidden.remove(&pane);
            if !state.weights.contains_key(&pane) {
                let weight = mean_weight(state);
                state.weights.insert(pane, weight);
            }
        } else {
            state.hidden.insert(pane);
        }
    }
    if let Some(&box_) = backend.widgets.get(&splitter) {
        if !box_.is_null() {
            if let Some(&host) = backend.splitter.pane_hosts.get(&pane) {
                if !host.is_null() {
                    // The native host keeps its own weight across hide/show, so
                    // showing a pane again restores the divider positions.
                    rsf_splitter_set_pane_visible(box_, host, if visible { 1 } else { 0 });
                    rsf_splitter_queue_layout(box_);
                }
            }
        }
    }
}

/// Kept for callers that used the old GtkPaned reapply path; the custom
/// splitter maintains weights natively.
#[allow(dead_code)]
pub(crate) fn reapply(_backend: &mut Gtk3Backend, _id: EltId, _axis_override: Option<i32>) {}
