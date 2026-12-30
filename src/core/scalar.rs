use crate::types::{Color, PropValue, SelRange};

/// A view field holding one value, tracked by a dirty flag: replacing it marks the
/// field dirty, and the runner re-evaluates whatever bindings depend on it.
///
/// The counterpart is [`Collection`](crate::core::Collection), which keeps a journal
/// of per-item changes. The distinction is *one value vs. a change-tracked sequence*,
/// not one vs. many — a `Scalar<Vec<String>>` is a perfectly ordinary field whose
/// value happens to be a list, replaced wholesale rather than edited item by item.
pub struct Scalar<T> {
    value: T,
    dirty: bool,
}

impl<T> Scalar<T> {
    pub fn new(value: T) -> Self {
        Self { value, dirty: true }
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    pub fn get_mut(&mut self) -> &mut T {
        self.dirty = true;
        &mut self.value
    }

    pub fn set(&mut self, value: T) {
        self.value = value;
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }
}

/// Reads a model field's type back out of a backend property value — the
/// write-back half of a `rs-model=` binding, used when the user edits a widget.
pub trait FromPropValue: Sized {
    fn from_prop_value(value: &PropValue) -> Option<Self>;
}

impl FromPropValue for String {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Text(s) => Some(s.clone()),
            PropValue::Int(v) => Some(v.to_string()),
            PropValue::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }
}

impl FromPropValue for bool {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

impl FromPropValue for i64 {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Int(v) => Some(*v),
            PropValue::Text(s) => s.parse().ok(),
            _ => None,
        }
    }
}

impl FromPropValue for i32 {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        i64::from_prop_value(value).map(|v| v as i32)
    }
}

impl FromPropValue for f64 {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Float(v) => Some(*v),
            PropValue::Int(v) => Some(*v as f64),
            PropValue::Text(s) => s.parse().ok(),
            _ => None,
        }
    }
}

impl FromPropValue for u32 {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        i64::from_prop_value(value).and_then(|v| u32::try_from(v).ok())
    }
}

impl FromPropValue for usize {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        i64::from_prop_value(value).and_then(|v| usize::try_from(v).ok())
    }
}

impl FromPropValue for Color {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Color(c) => Some(*c),
            _ => None,
        }
    }
}

impl FromPropValue for SelRange {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::SelRange(r) => Some(*r),
            _ => None,
        }
    }
}

impl FromPropValue for Vec<Vec<String>> {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Rows(rows) => Some(rows.clone()),
            _ => None,
        }
    }
}

impl FromPropValue for Vec<usize> {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Selection(rows) => Some(rows.clone()),
            _ => None,
        }
    }
}

impl FromPropValue for Vec<String> {
    fn from_prop_value(value: &PropValue) -> Option<Self> {
        match value {
            PropValue::Options(opts) => Some(opts.clone()),
            _ => None,
        }
    }
}

/// Write a user-driven widget change into the model field behind it. A value
/// of the wrong shape for the field is ignored rather than clobbering it.
pub fn apply_to_scalar<T: FromPropValue>(scalar: &mut Scalar<T>, value: &PropValue) {
    if let Some(v) = T::from_prop_value(value) {
        scalar.set(v);
    }
}

/// The write-back half of `rs-model=`, over whatever kind of field is behind it.
/// The view macro emits one call per model field without knowing the field's type,
/// so both container shapes have to be handled.
pub trait ApplyPropChange {
    fn apply_prop_change(&mut self, value: &crate::types::PropValue);
}

impl<T: FromPropValue> ApplyPropChange for Scalar<T> {
    fn apply_prop_change(&mut self, value: &crate::types::PropValue) {
        apply_to_scalar(self, value);
    }
}

/// A collection is filled by the program, not by the user editing a widget, so
/// there is nothing to write back into it.
impl<T> ApplyPropChange for crate::core::collection::Collection<T> {
    fn apply_prop_change(&mut self, _value: &crate::types::PropValue) {}
}

/// The push half of `rs-model=`: sends a dirty model field to the backend under the
/// message its widget declared for it — the node's `model_prop`, copied from the
/// widget's [`MODEL_PROP`](crate::core::Widget::MODEL_PROP) at mount. A widget that
/// declares no message takes no push at all.
///
/// This is where *every* update after the first one happens, because a `rs-model=`
/// attribute has no `{{ … }}` binding behind it and cannot be given one: the view
/// macro leaves model attributes out of binder generation, since `rs-model="name"`
/// names a field rather than producing a value. Mount sends the initial value; this
/// sends the rest.
///
/// Clearing the dirty flag is deliberately *not* done here. `run_update_pass` clears
/// the view once the whole pass is over, which is what lets two widgets bound to one
/// field both receive the update instead of only whichever the loop reached first.
pub trait SyncModel {
    fn sync_model(&mut self, tree: &mut crate::tree::WidgetTree, id: crate::tree::EltId);
}

impl<T: crate::core::attr::ToPropValue> SyncModel for Scalar<T> {
    fn sync_model(&mut self, tree: &mut crate::tree::WidgetTree, id: crate::tree::EltId) {
        if !self.is_dirty() {
            return;
        }
        let Some(kind) = tree.node(id).model_prop else {
            return;
        };
        tree.push_model_prop(id, kind, self.get().to_prop_value());
    }
}

/// The `rs-selection=` half of [`SyncModel`], and a plain function rather than a trait
/// beside it: a model field looks up on the node which message it travels under,
/// because the widget declares that and a `Collection` answers differently from a
/// `Scalar`. A selection is always a [`Selection`](crate::types::PropKind::Selection),
/// so there is nothing to dispatch on.
pub fn sync_selection<T: crate::core::attr::ToPropValue>(
    scalar: &mut Scalar<T>,
    tree: &mut crate::tree::WidgetTree,
    id: crate::tree::EltId,
) {
    if !scalar.is_dirty() {
        return;
    }
    tree.push_model_prop(
        id,
        crate::types::PropKind::Selection,
        scalar.get().to_prop_value(),
    );
}

impl<T: Clone> SyncModel for crate::core::collection::Collection<T>
where
    Vec<T>: crate::core::attr::ToPropValue,
{
    fn sync_model(&mut self, tree: &mut crate::tree::WidgetTree, id: crate::tree::EltId) {
        use crate::core::attr::ToPropValue;
        if !self.is_dirty() {
            return;
        }
        // Model sync still sends the whole list; the journal stays available for
        // repeat relations during this update pass and is cleared at its end.
        let Some(kind) = tree.node(id).model_prop else {
            return;
        };
        tree.push_model_prop(id, kind, self.get().to_vec().to_prop_value());
    }
}

impl<T: Default> Default for Scalar<T> {
    fn default() -> Self {
        Self {
            value: T::default(),
            dirty: true,
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Scalar<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scalar")
            .field("value", &self.value)
            .field("dirty", &self.dirty)
            .finish()
    }
}

use std::fmt;
