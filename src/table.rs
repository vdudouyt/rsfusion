//! Table row/cell support shared by every port.
//!
//! `<Table>` is still a native widget per port, but its rows are no longer
//! sequences of strings. The template declares a `<Header>` and repeated
//! `<Row>`s; each `<Cell>` mounts an ordinary widget, which the port places in
//! the native table. This module owns the bookkeeping that is common to all
//! ports: row indexes, the row count sent to the backend, and rebuilding the
//! rows when a repeat source changes.

use crate::decl::{Element, Ui};
use crate::repeat::{Rebuild, RepeatContext, RepeatEntry};
use crate::tree::{EltId, WidgetTree};
use crate::types::{PropKind, PropValue};
use std::cell::RefCell;
use std::collections::HashSet;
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
    let entry = TableRepeat {
        table,
        base,
        state: Rc::clone(&ui.state),
        items,
        body,
        cells: RefCell::new(Vec::new()),
        marker: PhantomData,
    };

    // The first build happens now, exactly like `Ui::repeat`; later builds are
    // driven from the update pass. Borrow from a local `Rc` clone so the slice
    // stays live while `ui` is mutably used to mount the cells.
    let state_rc = Rc::clone(&ui.state);
    let state = state_rc.borrow();
    let current = (entry.items)(&state);
    let created = build_rows(ui, table, base, current, &entry.body);
    *entry.cells.borrow_mut() = created;
    set_row_count_in(ui.tree, table, base + current.len());
    drop(state);

    ui.repeats
        .push(RepeatEntry::new_custom(table, field, Box::new(entry)));
}

/// Build every row into `table`, returning the cell nodes that were created.
fn build_rows<S, T, B>(
    ui: &mut Ui<'_, S>,
    table: EltId,
    base: usize,
    items: &[T],
    body: &B,
) -> Vec<EltId>
where
    S: 'static,
    T: 'static,
    B: for<'u> Fn(&mut Ui<'u, S>, usize, &T),
{
    let before: HashSet<EltId> = ui.tree.children(table).into_iter().collect();
    let old_parent = ui.parent;
    ui.parent = Some(table);
    for (index, item) in items.iter().enumerate() {
        (body)(ui, base + index, item);
    }
    ui.parent = old_parent;
    ui.tree
        .children(table)
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect()
}

struct TableRepeat<S: 'static, T: 'static, I, B> {
    table: EltId,
    base: usize,
    state: Rc<RefCell<S>>,
    items: I,
    body: B,
    /// The cell nodes this repeat created last time. A rebuild removes exactly
    /// these, leaving static rows and anything else in the table alone.
    cells: RefCell<Vec<EltId>>,
    marker: PhantomData<fn() -> T>,
}

impl<S, T, I, B> Rebuild for TableRepeat<S, T, I, B>
where
    S: 'static,
    T: 'static,
    I: for<'r> Fn(&'r S) -> &'r [T],
    B: for<'u> Fn(&mut Ui<'u, S>, usize, &T),
{
    fn rebuild(&self, ctx: &mut RepeatContext<'_>) {
        for id in self.cells.borrow_mut().drain(..) {
            if ctx.tree.contains(id) {
                ctx.tree.remove_subtree(id);
            }
        }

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
        let current = (self.items)(&state);
        let created = build_rows(&mut ui, self.table, self.base, current, &self.body);
        *self.cells.borrow_mut() = created;
        set_row_count_in(ctx.tree, self.table, self.base + current.len());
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
