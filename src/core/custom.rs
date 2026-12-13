use crate::tree::{EltId, WidgetTree};

/// Marker for a widget field that declares a children slot.
///
/// Built-in container widgets declare one as a `#[children]` field. A compound
/// widget's template names the actual splice point with `<Children/>`; the
/// declarative frontend does not populate the field's builder.
pub struct Children {
    build: Option<Box<dyn FnOnce(&mut WidgetTree, EltId) + 'static>>,
}

impl Default for Children {
    fn default() -> Self {
        Self { build: None }
    }
}

impl Children {
    pub fn new(f: impl FnOnce(&mut WidgetTree, EltId) + 'static) -> Self {
        Self { build: Some(Box::new(f)) }
    }

    pub fn mount_into(&mut self, tree: &mut WidgetTree, parent: EltId) {
        if let Some(f) = self.build.take() {
            f(tree, parent);
        }
    }
}
