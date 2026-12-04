use crate::tree::{EltId, WidgetTree};

/// Slot for caller-provided widget children.
///
/// Every widget that accepts children declares one as a `#[children]` field; the
/// view macro fills it with a closure before mounting. What `mount` then does with
/// it is the widget's business: a container splices the children straight under its
/// own node, while a compound widget's template splices them at its `<Children/>`
/// position. A widget with no `#[children]` field rejects children at compile time,
/// because the assignment the macro emits has nowhere to land.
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
