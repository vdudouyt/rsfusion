//! Runtime support for repeat containers.
//!
//! A repeat owns a plain `VStack` container, the root nodes of each logical
//! row, and a closure that mounts one row. When a `Collection` journal is
//! available, inserts, removes and updates remount only their affected row;
//! resets and sources without a journal rebuild the whole container.
//!
//! The entries are type-erased: a compound widget's repeat runs with the
//! component's own state, while the container list lives on the top-level
//! [`Declarative`] view. The source field index is global (component fields are
//! registered as external fields), so the dirty check works for both kinds.

use crate::core::collection::Delta;
use crate::decl::{BindingEntry, ConditionEntry, Declarative, ExternalFields, Ui};
use crate::tree::{EltId, WidgetTree};
use crate::types::WindowConfig;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

/// Mount one row's direct children under `parent` at child index `insert_at`,
/// returning the root nodes that were created.
pub(crate) fn mount_children<S: 'static>(
    ui: &mut Ui<'_, S>,
    parent: EltId,
    insert_at: usize,
    build: impl FnOnce(&mut Ui<'_, S>),
) -> Vec<EltId> {
    let before = ui.tree.children(parent).len();
    let old_parent = ui.parent;
    let old_insert = ui.insert_at;
    ui.parent = Some(parent);
    ui.insert_at = Some(insert_at);
    build(ui);
    ui.parent = old_parent;
    ui.insert_at = old_insert;
    let after = ui.tree.children(parent);
    let added = after.len() - before;
    after[insert_at..insert_at + added].to_vec()
}

pub(crate) fn remove_nodes(tree: &mut WidgetTree, nodes: Vec<EltId>) {
    for id in nodes {
        if tree.contains(id) {
            tree.remove_subtree(id);
        }
    }
}

/// Which final item a delta's inserted/updated row should mount. Reverse
/// replay resolves final indices even when later deltas shift earlier ones.
pub(crate) struct DeltaPlan {
    pub(crate) insert_final: Vec<Option<usize>>,
    pub(crate) update_final: Vec<Option<usize>>,
}

pub(crate) fn plan_deltas(deltas: &[Delta], final_len: usize) -> Option<DeltaPlan> {
    let mut slots: Vec<Option<usize>> = (0..final_len).map(Some).collect();
    let mut insert_final = vec![None; deltas.len()];
    let mut update_final = vec![None; deltas.len()];
    for (step, delta) in deltas.iter().enumerate().rev() {
        match *delta {
            Delta::Insert(i) => {
                if i >= slots.len() {
                    return None;
                }
                insert_final[step] = slots.remove(i);
            }
            Delta::Remove(i) => {
                if i > slots.len() {
                    return None;
                }
                slots.insert(i, None);
            }
            Delta::Update(i) => {
                if i >= slots.len() {
                    return None;
                }
                update_final[step] = slots[i];
            }
            Delta::Reset => return None,
        }
    }
    Some(DeltaPlan {
        insert_final,
        update_final,
    })
}

/// One repeat relation: its container, the field that decides when to rebuild,
/// and the type-erased body.
pub(crate) struct RepeatEntry {
    container: EltId,
    field: usize,
    rebuild: Box<dyn Rebuild>,
}

pub(crate) trait Rebuild {
    fn rebuild(&self, ctx: &mut RepeatContext<'_>, deltas: Option<&[Delta]>);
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
        rows: Vec<Vec<EltId>>,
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
            rebuild: Box::new(RepeatImpl {
                container,
                state,
                rows: RefCell::new(rows),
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
            rebuild,
        }
    }
}

struct RepeatImpl<S: 'static, T: 'static, I, B> {
    container: EltId,
    state: Rc<RefCell<S>>,
    rows: RefCell<Vec<Vec<EltId>>>,
    items: I,
    body: B,
    marker: PhantomData<fn() -> (S, T)>,
}

impl<S, T, I, B> RepeatImpl<S, T, I, B>
where
    S: 'static,
    T: 'static,
    I: for<'r> Fn(&'r S) -> &'r [T],
    B: for<'u> Fn(&mut Ui<'u, S>, &T),
{
    fn apply_deltas(
        &self,
        ui: &mut Ui<'_, S>,
        items: &[T],
        rows: &mut Vec<Vec<EltId>>,
        deltas: &[Delta],
        plan: &DeltaPlan,
    ) -> bool {
        for (step, delta) in deltas.iter().enumerate() {
            match *delta {
                Delta::Insert(i) => {
                    if i > rows.len() {
                        return false;
                    }
                    let nodes = match plan.insert_final[step] {
                        Some(final_index) => {
                            let Some(item) = items.get(final_index) else {
                                return false;
                            };
                            let at: usize = rows[..i].iter().map(Vec::len).sum();
                            mount_children(ui, self.container, at, |ui| (self.body)(ui, item))
                        }
                        None => Vec::new(),
                    };
                    rows.insert(i, nodes);
                }
                Delta::Remove(i) => {
                    if i >= rows.len() {
                        return false;
                    }
                    let old = rows.remove(i);
                    remove_nodes(ui.tree, old);
                }
                Delta::Update(i) => {
                    if i >= rows.len() {
                        return false;
                    }
                    if let Some(final_index) = plan.update_final[step] {
                        let Some(item) = items.get(final_index) else {
                            return false;
                        };
                        let old = std::mem::take(&mut rows[i]);
                        remove_nodes(ui.tree, old);
                        let at: usize = rows[..i].iter().map(Vec::len).sum();
                        rows[i] =
                            mount_children(ui, self.container, at, |ui| (self.body)(ui, item));
                    }
                }
                Delta::Reset => return false,
            }
        }
        rows.len() == items.len()
    }
}

impl<S, T, I, B> Rebuild for RepeatImpl<S, T, I, B>
where
    S: 'static,
    T: 'static,
    I: for<'r> Fn(&'r S) -> &'r [T],
    B: for<'u> Fn(&mut Ui<'u, S>, &T),
{
    fn rebuild(&self, ctx: &mut RepeatContext<'_>, deltas: Option<&[Delta]>) {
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
        let items = (self.items)(&state);
        let mut rows = self.rows.borrow_mut();
        if let Some(deltas) = deltas {
            if !deltas.is_empty() && !deltas.contains(&Delta::Reset) {
                if let Some(plan) = plan_deltas(deltas, items.len()) {
                    if self.apply_deltas(&mut ui, items, &mut rows, deltas, &plan) {
                        return;
                    }
                }
            }
        }

        ui.tree.remove_children(self.container);
        rows.clear();
        for item in items {
            let at = ui.tree.children(self.container).len();
            let nodes = mount_children(&mut ui, self.container, at, |ui| (self.body)(ui, item));
            rows.push(nodes);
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

            let deltas = self.repeat_field_deltas(entry.field);
            let mut ctx = RepeatContext {
                tree: &mut *tree,
                bindings: &mut self.bindings,
                conditions: &mut self.conditions,
                repeats: &mut kept,
                config: &mut self.config,
                externals: &mut self.externals,
            };
            entry.rebuild.rebuild(&mut ctx, deltas.as_deref());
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

    fn repeat_field_deltas(&self, index: usize) -> Option<Vec<Delta>> {
        if let Some(field) = self.fields.iter().find(|field| field.index == index) {
            return (field.deltas)(&self.state.borrow());
        }
        self.externals.deltas(index)
    }
}
