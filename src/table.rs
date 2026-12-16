//! Table row/cell support shared by every port.
//!
//! `<Table>` is still a native widget per port, but its rows are no longer
//! sequences of strings. The template declares a `<Header>` and repeated
//! `<Row>`s; each `<Cell>` mounts an ordinary widget, which the port places in
//! the native table. This module owns the bookkeeping that is common to all
//! ports: row indexes, the row count sent to the backend, and applying
//! collection journal deltas so only changed rows are rebuilt.

use crate::core::collection::Delta;
use crate::decl::{Element, Ui};
use crate::repeat::{
    mount_children, plan_deltas, remove_nodes, DeltaPlan, Rebuild, RepeatContext, RepeatEntry,
};
use crate::tree::{EltId, WidgetTree};
use crate::types::{PropKind, PropValue};
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

/// Tell the backend how many rows the table has. The old table protocol still
/// carries rows as `Vec<Vec<String>>`; an empty inner vector means "this row is
/// made of native cell widgets", not "this row has no columns".
pub fn set_row_count<S: 'static>(ui: &mut Ui<'_, S>, table: EltId, count: usize) {
    set_row_count_in(ui.tree, table, count);
}

fn set_row_count_in(tree: &mut WidgetTree, table: EltId, count: usize) {
    tree.set_prop(
        table,
        PropKind::Rows,
        PropValue::Rows(vec![Vec::new(); count]),
    );
}

/// Expand one repeated `<Row>` into cells under `table`.
///
/// `base` is the number of static rows declared before the repeated block, so
/// the row indexes the callbacks report are indexes into the whole table.
#[doc(hidden)]
pub fn repeat_rows<S, T, I, B>(
    ui: &mut Ui<'_, S>,
    table: EltId,
    field: usize,
    base: usize,
    items: I,
    body: B,
) where
    S: 'static,
    T: 'static,
    I: for<'r> Fn(&'r S) -> &'r [T] + 'static,
    B: for<'u> Fn(&mut Ui<'u, S>, usize, &T) + 'static,
{
    let first_child = ui.tree.children(table).len();
    let entry = TableRepeat {
        table,
        base,
        first_child,
        state: Rc::clone(&ui.state),
        items,
        body,
        rows: RefCell::new(Vec::new()),
        marker: PhantomData,
    };

    // The first build happens now, exactly like `Ui::repeat`; later builds are
    // driven from the update pass. Borrow from a local `Rc` clone so the slice
    // stays live while `ui` is mutably used to mount the cells.
    let state_rc = Rc::clone(&ui.state);
    let state = state_rc.borrow();
    let current = (entry.items)(&state);
    let mut rows = Vec::with_capacity(current.len());
    let mut at = first_child;
    for (index, item) in current.iter().enumerate() {
        let nodes = mount_children(ui, table, at, |ui| {
            (entry.body)(ui, base + index, item);
        });
        at += nodes.len();
        rows.push(nodes);
    }
    *entry.rows.borrow_mut() = rows;
    set_row_count_in(ui.tree, table, base + current.len());
    drop(state);

    ui.repeats
        .push(RepeatEntry::new_custom(table, field, Box::new(entry)));
}

struct TableRepeat<S: 'static, T: 'static, I, B> {
    table: EltId,
    base: usize,
    /// Child index where the repeated rows start, after any static rows.
    first_child: usize,
    state: Rc<RefCell<S>>,
    items: I,
    body: B,
    /// The cell nodes each logical row created last time. A rebuild only
    /// removes rows it is replacing or deleting, leaving static rows and
    /// untouched repeated rows alone.
    rows: RefCell<Vec<Vec<EltId>>>,
    marker: PhantomData<fn() -> T>,
}

impl<S, T, I, B> TableRepeat<S, T, I, B>
where
    S: 'static,
    T: 'static,
    I: for<'r> Fn(&'r S) -> &'r [T],
    B: for<'u> Fn(&mut Ui<'u, S>, usize, &T),
{
    fn child_index(&self, rows: &[Vec<EltId>], index: usize) -> usize {
        self.first_child + rows[..index].iter().map(Vec::len).sum::<usize>()
    }

    fn renumber_rows(&self, tree: &mut WidgetTree, rows: &[Vec<EltId>], from: usize) {
        for (index, row) in rows.iter().enumerate().skip(from) {
            let new_row = self.base + index;
            for &id in row {
                if let Some((old_row, column)) = tree.node(id).table_cell {
                    if old_row != new_row {
                        tree.set_table_cell_in(self.table, id, new_row, column);
                    }
                }
            }
        }
    }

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
                            let at = self.child_index(rows, i);
                            mount_children(ui, self.table, at, |ui| {
                                (self.body)(ui, self.base + i, item);
                            })
                        }
                        None => Vec::new(),
                    };
                    rows.insert(i, nodes);
                    self.renumber_rows(ui.tree, rows, i);
                }
                Delta::Remove(i) => {
                    if i >= rows.len() {
                        return false;
                    }
                    let old = rows.remove(i);
                    remove_nodes(ui.tree, old);
                    self.renumber_rows(ui.tree, rows, i);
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
                        let at = self.child_index(rows, i);
                        rows[i] = mount_children(ui, self.table, at, |ui| {
                            (self.body)(ui, self.base + i, item);
                        });
                    }
                }
                Delta::Reset => return false,
            }
        }
        rows.len() == items.len()
    }
}

impl<S, T, I, B> Rebuild for TableRepeat<S, T, I, B>
where
    S: 'static,
    T: 'static,
    I: for<'r> Fn(&'r S) -> &'r [T],
    B: for<'u> Fn(&mut Ui<'u, S>, usize, &T),
{
    fn rebuild(&self, ctx: &mut RepeatContext<'_>, deltas: Option<&[Delta]>) {
        let mut ui = Ui {
            tree: &mut *ctx.tree,
            bindings: &mut *ctx.bindings,
            conditions: &mut *ctx.conditions,
            repeats: &mut *ctx.repeats,
            state: Rc::clone(&self.state),
            parent: Some(self.table),
            children_at: None,
            insert_at: None,
            config: &mut *ctx.config,
            externals: &mut *ctx.externals,
        };
        let state_rc = Rc::clone(&self.state);
        let state = state_rc.borrow();
        let items = (self.items)(&state);
        let mut rows = self.rows.borrow_mut();
        if let Some(deltas) = deltas {
            if !deltas.is_empty() && !deltas.contains(&Delta::Reset) {
                if let Some(plan) = plan_deltas(deltas, items.len()) {
                    if self.apply_deltas(&mut ui, items, &mut rows, deltas, &plan) {
                        set_row_count_in(ui.tree, self.table, self.base + rows.len());
                        return;
                    }
                }
            }
        }

        for row in rows.drain(..) {
            remove_nodes(ui.tree, row);
        }
        let mut at = self.first_child;
        for (index, item) in items.iter().enumerate() {
            let nodes = mount_children(&mut ui, self.table, at, |ui| {
                (self.body)(ui, self.base + index, item);
            });
            at += nodes.len();
            rows.push(nodes);
        }
        set_row_count_in(ui.tree, self.table, self.base + rows.len());
    }
}

impl<'u, 'a, S: 'static> Element<'u, 'a, S> {
    /// Mark this widget as the native child of one table cell. The row index is
    /// supplied by the generated row/repeat code; the column is the position of
    /// the `<Cell>` inside its `<Row>`.
    #[doc(hidden)]
    pub fn table_cell(self, table: EltId, row: usize, column: usize) -> Self {
        if self.ui.tree.parent(self.id) != Some(table) {
            panic!("a table cell must be a direct child of its <Table>");
        }
        self.ui.tree.set_table_cell_in(table, self.id, row, column);
        self
    }
}
