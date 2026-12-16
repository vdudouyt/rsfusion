//! Runtime support for repeat containers.
//!
//! A repeat owns a plain `VStack` container and a closure that rebuilds its
//! children. Rebuilding removes the old child subtree and mounts the template
//! again, so the backend sees the same create/destroy/property messages it
//! already understands.
//!
//! The entries are type-erased: a compound widget's repeat runs with the
//! component's own state, while the container list lives on the top-level
//! [`Declarative`] view. The source field index is global (component fields are
//! registered as external fields), so the dirty check works for both kinds.

use crate::decl::{BindingEntry, ConditionEntry, Declarative, ExternalFields, Ui};
use crate::tree::{EltId, WidgetTree};
use crate::types::WindowConfig;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

/// One repeat relation: its container, the field that decides when to rebuild,
/// and the type-erased body.
pub(crate) struct RepeatEntry {
    container: EltId,
    field: usize,
    /// Ordinary repeats own every child of their container. A table repeat
    /// shares the table with static rows and cells, and removes only the nodes
    /// it created.
    clears_container: bool,
    rebuild: Box<dyn Rebuild>,
}

pub(crate) trait Rebuild {
    fn rebuild(&self, ctx: &mut RepeatContext<'_>);
}

/// The registries a rebuilt body needs. They all belong to the top-level view;
/// the body supplies its own component state when it constructs a `Ui`.
pub(crate) struct RepeatContext<'a> {
    pub(crate) tree: &'a mut WidgetTree,
    pub(crate) bindings: &'a mut Vec<BindingEntry>,
    pub(crate) conditions: &'a mut Vec<ConditionEntry>,
    pub(crate) repeats: &'a mut Vec<RepeatEntry>,
    pub(crate) config: &'a mut Option<WindowConfig>,
    pub(crate) externals: &'a mut ExternalFields,
}

impl RepeatEntry {
    pub(crate) fn new<S, T, I, B>(
        container: EltId,
        field: usize,
        state: Rc<RefCell<S>>,
        items: I,
        body: B,
    ) -> Self
    where
        S: 'static,
        T: 'static,
        I: for<'r> Fn(&'r S) -> &'r [T] + 'static,
        B: for<'u> Fn(&mut Ui<'u, S>, &T) + 'static,
    {
        Self {
            container,
            field,
            clears_container: true,
            rebuild: Box::new(RepeatImpl {
                container,
                state,
                items,
                body,
                marker: PhantomData,
            }),
        }
    }

    /// A relation that manages its own children, such as a table's repeated
    /// rows, which live beside static rows in the same table node.
    pub(crate) fn new_custom(container: EltId, field: usize, rebuild: Box<dyn Rebuild>) -> Self {
        Self {
            container,
            field,
            clears_container: false,
            rebuild,
        }
    }
}

struct RepeatImpl<S: 'static, T: 'static, I, B> {
    container: EltId,
    state: Rc<RefCell<S>>,
    items: I,
    body: B,
    marker: PhantomData<fn() -> (S, T)>,
}

impl<S, T, I, B> Rebuild for RepeatImpl<S, T, I, B>
where
    S: 'static,
    T: 'static,
    I: for<'r> Fn(&'r S) -> &'r [T],
    B: for<'u> Fn(&mut Ui<'u, S>, &T),
{
    fn rebuild(&self, ctx: &mut RepeatContext<'_>) {
        let mut ui = Ui {
            tree: &mut *ctx.tree,
            bindings: &mut *ctx.bindings,
            conditions: &mut *ctx.conditions,
            repeats: &mut *ctx.repeats,
            state: Rc::clone(&self.state),
            parent: Some(self.container),
            children_at: None,
            insert_at: None,
            config: &mut *ctx.config,
            externals: &mut *ctx.externals,
        };
        let state = self.state.borrow();
        for item in (self.items)(&state) {
            (self.body)(&mut ui, item);
        }
    }
}

impl<S: 'static> Declarative<S> {
    pub(crate) fn rebuild_repeats(&mut self, tree: &mut WidgetTree) {
        if self.repeats.is_empty() {
            return;
        }

        let mut old = std::mem::take(&mut self.repeats);
        let mut kept = Vec::with_capacity(old.len());
        for entry in old.drain(..) {
            // An enclosing repeat may have destroyed this repeat's container
            // already; its entry has nothing left to drive.
            if !tree.contains(entry.container) {
                continue;
            }

            if !self.repeat_field_dirty(entry.field) {
                kept.push(entry);
                continue;
            }

            if entry.clears_container {
                tree.remove_children(entry.container);
            }
            let mut ctx = RepeatContext {
                tree: &mut *tree,
                bindings: &mut self.bindings,
                conditions: &mut self.conditions,
                repeats: &mut kept,
                config: &mut self.config,
                externals: &mut self.externals,
            };
            entry.rebuild.rebuild(&mut ctx);
            // The entry describes the container, not the children that were just
            // replaced, so it survives the rebuild and can react to the next
            // collection change.
            kept.push(entry);
        }
        // Nested repeats whose containers an enclosing repeat removed are stale,
        // even if they were processed before their ancestor in this pass.
        kept.retain(|entry| tree.contains(entry.container));
        self.repeats = kept;
    }

    /// A top-level field or a component field registered through `external_field`.
    fn repeat_field_dirty(&self, index: usize) -> bool {
        if let Some(field) = self.fields.iter().find(|field| field.index == index) {
            if (field.is_dirty)(&self.state.borrow()) {
                return true;
            }
        }
        self.externals.is_dirty(index)
    }
}
