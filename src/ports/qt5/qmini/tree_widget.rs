//! Minimal FFI surface for `QTreeWidget` / `QTreeWidgetItem`.
//!
//! The tree's items own their `QTreeWidgetItem`s (Qt deletes them when the
//! widget is cleared or destroyed), so every item we build is allocated with
//! C++ `operator new` and handed over by `addTopLevelItem` / `addChild`.
//!
//! Signals carry a `QTreeWidgetItem*`, while the rest of WidgetLab speaks in
//! zero-based top-level row indices. The item is mapped back to the root it
//! hangs from while the hierarchy is built; `tree_top_level_row` consults that
//! map, falling back to `indexOfTopLevelItem` for a root item.

use super::header_view::*;
use super::memory::*;
use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, MaybeUninit};
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QTreeWidget {
    _data: [u8; SIZEOF_QTREEWIDGET],
}

#[repr(C, align(8))]
pub struct QTreeWidgetItem {
    _data: [u8; SIZEOF_QTREEWIDGETITEM],
}

/// Every item of one native tree, plus the top-level row each one belongs to.
#[derive(Default)]
struct TreeIndex {
    items: Vec<usize>,
    top_of: HashMap<usize, usize>,
}

thread_local! {
    static TREE_INDEX: RefCell<HashMap<usize, TreeIndex>> = RefCell::new(HashMap::new());
}

/// Forget the items of `tree` (the native ones are about to be deleted).
pub fn tree_index_clear(tree: *mut QTreeWidget) {
    TREE_INDEX.with(|index| {
        index.borrow_mut().remove(&(tree as usize));
    });
}

fn tree_index_record(tree: *mut QTreeWidget, item: *mut QTreeWidgetItem, top_row: usize) {
    TREE_INDEX.with(|index| {
        let mut index = index.borrow_mut();
        let entry = index.entry(tree as usize).or_default();
        entry.items.push(item as usize);
        entry.top_of.insert(item as usize, top_row);
    });
}

/// The zero-based top-level row `item` hangs from, if it belongs to `tree`.
pub unsafe fn tree_top_level_row(
    tree: *mut QTreeWidget,
    item: *mut QTreeWidgetItem,
) -> Option<usize> {
    if item.is_null() {
        return None;
    }
    let cached = TREE_INDEX.with(|index| {
        let index = index.borrow();
        index
            .get(&(tree as usize))
            .and_then(|entry| entry.top_of.get(&(item as usize)).copied())
    });
    if cached.is_some() {
        return cached;
    }
    // A root item (or one built before the index was recorded) is still
    // answerable directly from Qt.
    let row = TreeWidget_indexOfTopLevelItem(tree, item);
    (row >= 0).then_some(row as usize)
}

/// Top-level rows (once each, ascending) that currently have a selected item
/// somewhere in their subtree.
pub unsafe fn tree_selected_rows(tree: *mut QTreeWidget) -> Vec<usize> {
    let items: Vec<(usize, usize)> = TREE_INDEX.with(|index| {
        let index = index.borrow();
        let Some(entry) = index.get(&(tree as usize)) else {
            return Vec::new();
        };
        entry
            .items
            .iter()
            .filter_map(|&item| entry.top_of.get(&item).map(|&top| (item, top)))
            .collect()
    });

    let mut rows = Vec::new();
    for (item, top) in items {
        if QTreeWidgetItem_isSelected(item as *const QTreeWidgetItem) && !rows.contains(&top) {
            rows.push(top);
        }
    }
    rows.sort_unstable();
    rows
}

/// Remove every row of `tree` and forget the item index with them.
pub unsafe fn tree_clear(tree: *mut QTreeWidget) {
    TreeWidget_clear(tree);
    tree_index_clear(tree);
}

/// Replace the tree's header with `labels` (one per column).
pub unsafe fn tree_set_headers(tree: *mut QTreeWidget, labels: &[String]) {
    TreeWidget_setColumnCount(tree, labels.len() as c_int);
    let header = cpp_operator_new(size_of::<QTreeWidgetItem>()) as *mut QTreeWidgetItem;
    std::ptr::write_bytes(header as *mut u8, 0, size_of::<QTreeWidgetItem>());
    TreeItem_init(header, 0);
    for (column, label) in labels.iter().enumerate() {
        TreeItem_setText(header, column as c_int, label);
    }
    TreeWidget_setHeaderItem(tree, header);
}

/// Build one item from `cells`, attach it under `parent` (or at top level when
/// `parent` is null), and remember which top-level row it belongs to.
pub unsafe fn tree_add_item(
    tree: *mut QTreeWidget,
    parent: *mut QTreeWidgetItem,
    cells: &[String],
    top_row: usize,
) -> *mut QTreeWidgetItem {
    let item = cpp_operator_new(size_of::<QTreeWidgetItem>()) as *mut QTreeWidgetItem;
    std::ptr::write_bytes(item as *mut u8, 0, size_of::<QTreeWidgetItem>());
    TreeItem_init(item, 0);
    for (column, text) in cells.iter().enumerate() {
        TreeItem_setText(item, column as c_int, text);
    }
    if parent.is_null() {
        TreeWidget_addTopLevelItem(tree, item);
    } else {
        TreeItem_addChild(parent, item);
    }
    tree_index_record(tree, item, top_row);
    item
}

/// `QTreeWidgetItem::setText` is header-inline and exports no symbol; it is a
/// thin wrapper over `setData(column, Qt::DisplayRole, QVariant(text))`.
pub unsafe fn TreeItem_setText(item: *mut QTreeWidgetItem, column: c_int, text: &str) {
    let text = QString::from_str(text);
    let mut variant = MaybeUninit::<QVariant>::uninit();
    TreeWidget_QVariant_initString(variant.as_mut_ptr(), &text);
    TreeItem_setData(item, column, 0, variant.as_ptr());
    TreeWidget_QVariant_destroy(variant.as_mut_ptr());
}

// ---- slots ----

// QSlotObjectBase::ImplFn operation codes (slots.rs keeps its own private).
const TREE_SLOT_DESTROY: c_int = 0;
const TREE_SLOT_CALL: c_int = 1;
const TREE_SLOT_COMPARE: c_int = 2;

/// Slot object for the `itemClicked` / `itemDoubleClicked` signature
/// `(QTreeWidgetItem*, int)` — a pointer argument followed by an int.
#[repr(C)]
pub struct RustSlotObjectP2 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(*const c_void, c_int)>,
}

pub unsafe extern "C" fn rust_slot_impl_p2(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this2 = this as *mut RustSlotObjectP2;
    match which {
        TREE_SLOT_CALL => {
            // args[1] points at the item pointer argument; args[2] at the int.
            let item = *(args.add(1) as *const *const c_void);
            let column = *(args.add(2) as *const *const c_int);
            let callback = &*(*this2).callback;
            let (item, column) = (item, *column);
            crate::panic_guard::guard(|| callback(item, column));
        }
        TREE_SLOT_DESTROY => {
            let _ = Box::from_raw((*this2).callback);
            let _ = Box::from_raw(this2);
        }
        TREE_SLOT_COMPARE => {
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

pub fn make_slot_object_p2<F: Fn(*const c_void, c_int) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(*const c_void, c_int)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectP2 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_p2,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Connect `QTreeWidget::itemClicked(QTreeWidgetItem*, int)`.
pub unsafe fn connect_tree_item_clicked<F: Fn(*mut QTreeWidgetItem, c_int) + 'static>(
    tree: *mut QTreeWidget,
    f: F,
) {
    let slot_obj = make_slot_object_p2(move |item, column| {
        f(item as *mut QTreeWidgetItem, column);
    });
    connect_tree_signal(tree, TreeWidget_itemClicked as *const () as usize, slot_obj);
}

/// Connect `QTreeWidget::itemDoubleClicked(QTreeWidgetItem*, int)`.
pub unsafe fn connect_tree_item_double_clicked<F: Fn(*mut QTreeWidgetItem, c_int) + 'static>(
    tree: *mut QTreeWidget,
    f: F,
) {
    let slot_obj = make_slot_object_p2(move |item, column| {
        f(item as *mut QTreeWidgetItem, column);
    });
    connect_tree_signal(
        tree,
        TreeWidget_itemDoubleClicked as *const () as usize,
        slot_obj,
    );
}

/// Connect `QTreeWidget::itemSelectionChanged()` (zero-arg).
pub unsafe fn connect_tree_selection_changed<F: Fn() + 'static>(tree: *mut QTreeWidget, f: F) {
    let slot_obj = make_slot_object(f);
    connect_tree_signal(
        tree,
        TreeWidget_itemSelectionChanged as *const () as usize,
        slot_obj,
    );
}

/// Connect the inherited `QWidget::customContextMenuRequested(const QPoint&)`.
pub unsafe fn connect_tree_custom_context_menu<F: Fn(c_int, c_int) + 'static>(
    tree: *mut QTreeWidget,
    f: F,
) {
    let slot_obj = make_slot_object_p1(move |point: *const c_void| {
        if !point.is_null() {
            let point = &*(point as *const QPoint);
            f(point.x, point.y);
        }
    });
    connect_tree_signal(
        tree,
        QWidget_customContextMenuRequested as *const () as usize,
        slot_obj,
    );
}

unsafe fn connect_tree_signal(
    tree: *mut QTreeWidget,
    signal: usize,
    slot_obj: *mut RustSlotObject,
) {
    let signal_ptr = MemberFnPtr {
        ptr: signal,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        tree as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        tree as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &TreeWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

extern "C" {

    // ---- QTreeWidget ----
    // QTreeWidget(QWidget* parent = nullptr)
    #[link_name = "_ZN11QTreeWidgetC1EP7QWidget"]
    pub fn TreeWidget_init(this: *mut QTreeWidget, parent: *mut QWidget);

    #[link_name = "_ZN11QTreeWidgetD1Ev"]
    pub fn TreeWidget_destroy(this: *mut QTreeWidget);

    // QTreeWidget::setColumnCount(int)
    #[link_name = "_ZN11QTreeWidget14setColumnCountEi"]
    pub fn TreeWidget_setColumnCount(this: *mut QTreeWidget, columns: c_int);

    // QTreeWidget::columnCount() const -> int
    #[link_name = "_ZNK11QTreeWidget11columnCountEv"]
    pub fn TreeWidget_columnCount(this: *const QTreeWidget) -> c_int;

    // QTreeWidget::setHeaderItem(QTreeWidgetItem*) — takes ownership.
    #[link_name = "_ZN11QTreeWidget13setHeaderItemEP15QTreeWidgetItem"]
    pub fn TreeWidget_setHeaderItem(this: *mut QTreeWidget, item: *mut QTreeWidgetItem);

    // QTreeWidget::clear()
    #[link_name = "_ZN11QTreeWidget5clearEv"]
    pub fn TreeWidget_clear(this: *mut QTreeWidget);

    // QTreeWidget::addTopLevelItem(QTreeWidgetItem*) — takes ownership.
    #[link_name = "_ZN11QTreeWidget15addTopLevelItemEP15QTreeWidgetItem"]
    pub fn TreeWidget_addTopLevelItem(this: *mut QTreeWidget, item: *mut QTreeWidgetItem);

    // QTreeWidget::topLevelItem(int) const -> QTreeWidgetItem*
    #[link_name = "_ZNK11QTreeWidget12topLevelItemEi"]
    pub fn TreeWidget_topLevelItem(this: *const QTreeWidget, index: c_int) -> *mut QTreeWidgetItem;

    // QTreeWidget::topLevelItemCount() const -> int
    #[link_name = "_ZNK11QTreeWidget17topLevelItemCountEv"]
    pub fn TreeWidget_topLevelItemCount(this: *const QTreeWidget) -> c_int;

    // QTreeWidget::indexOfTopLevelItem(QTreeWidgetItem*) const -> int
    #[link_name = "_ZNK11QTreeWidget19indexOfTopLevelItemEP15QTreeWidgetItem"]
    pub fn TreeWidget_indexOfTopLevelItem(
        this: *const QTreeWidget,
        item: *const QTreeWidgetItem,
    ) -> c_int;

    // QTreeWidget::itemAt(const QPoint&) const -> QTreeWidgetItem*
    #[link_name = "_ZNK11QTreeWidget6itemAtERK6QPoint"]
    pub fn TreeWidget_itemAt(
        this: *const QTreeWidget,
        point: *const QPoint,
    ) -> *mut QTreeWidgetItem;

    // ---- QTreeWidgetItem ----
    // QTreeWidgetItem(int type = Type)
    #[link_name = "_ZN15QTreeWidgetItemC1Ei"]
    pub fn TreeItem_init(this: *mut QTreeWidgetItem, item_type: c_int);

    #[link_name = "_ZN15QTreeWidgetItemD1Ev"]
    pub fn TreeItem_destroy(this: *mut QTreeWidgetItem);

    // QTreeWidgetItem::setData(int column, int role, const QVariant&)
    #[link_name = "_ZN15QTreeWidgetItem7setDataEiiRK8QVariant"]
    pub fn TreeItem_setData(
        this: *mut QTreeWidgetItem,
        column: c_int,
        role: c_int,
        value: *const QVariant,
    );

    // QTreeWidgetItem::addChild(QTreeWidgetItem*)
    #[link_name = "_ZN15QTreeWidgetItem8addChildEPS_"]
    pub fn TreeItem_addChild(this: *mut QTreeWidgetItem, child: *mut QTreeWidgetItem);

    // QTreeWidgetItem::setSelected(bool)
    #[link_name = "_ZN15QTreeWidgetItem11setSelectedEb"]
    pub fn TreeItem_setSelected(this: *mut QTreeWidgetItem, selected: bool);

    // QTreeWidgetItem::isSelected() const -> bool
    #[link_name = "_ZNK15QTreeWidgetItem10isSelectedEv"]
    pub fn QTreeWidgetItem_isSelected(this: *const QTreeWidgetItem) -> bool;

    // QTreeWidgetItem::setExpanded(bool)
    #[link_name = "_ZN15QTreeWidgetItem11setExpandedEb"]
    pub fn TreeItem_setExpanded(this: *mut QTreeWidgetItem, expanded: bool);

    // ---- QTreeView (base class helpers) ----
    // QTreeView::header() const -> QHeaderView*
    #[link_name = "_ZNK9QTreeView6headerEv"]
    pub fn TreeView_header(this: *const c_void) -> *mut QHeaderView;

    // QTreeView::setHeaderHidden(bool)
    #[link_name = "_ZN9QTreeView15setHeaderHiddenEb"]
    pub fn TreeView_setHeaderHidden(this: *mut c_void, hidden: bool);

    // QAbstractItemView::setAlternatingRowColors(bool)
    #[link_name = "_ZN17QAbstractItemView23setAlternatingRowColorsEb"]
    pub fn QAbstractItemView_setAlternatingRowColors(this: *mut c_void, on: bool);

    // ---- QVariant (names differ from table.rs so the two glob re-exports do
    // not collide) ----
    #[link_name = "_ZN8QVariantC1ERK7QString"]
    pub fn TreeWidget_QVariant_initString(this: *mut QVariant, value: *const QString);
    #[link_name = "_ZN8QVariantD1Ev"]
    pub fn TreeWidget_QVariant_destroy(this: *mut QVariant);

    // ---- signals (only their addresses are taken) ----
    #[link_name = "_ZN11QTreeWidget11itemClickedEP15QTreeWidgetItemi"]
    pub fn TreeWidget_itemClicked(this: *mut c_void, item: *mut c_void, column: c_int);

    #[link_name = "_ZN11QTreeWidget17itemDoubleClickedEP15QTreeWidgetItemi"]
    pub fn TreeWidget_itemDoubleClicked(this: *mut c_void, item: *mut c_void, column: c_int);

    #[link_name = "_ZN11QTreeWidget20itemSelectionChangedEv"]
    pub fn TreeWidget_itemSelectionChanged(this: *mut c_void);

    // QTreeWidget::staticMetaObject
    #[link_name = "_ZN11QTreeWidget16staticMetaObjectE"]
    pub static TreeWidget_staticMetaObject: QMetaObject;
}
