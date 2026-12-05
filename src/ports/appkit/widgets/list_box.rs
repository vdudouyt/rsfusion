//! `<ListBox>` — an `NSScrollView` around a single-column `NSTableView`.
//!
//! The list items arrive as `Options` (what Qt's `QListWidget` uses), the
//! selected rows as `Selection`, and a user click is reported back as
//! [`Event::SelectionChanged`]. The table is the data source *and* the
//! delegate, so one retained object serves both weak properties.
//!
//! `NSTableView` asks its data source for a row's string by index and hands the
//! delegate only a notification, so the rows themselves live in a per-element
//! side table: the native objects have nowhere to keep a `Vec<String>`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBorderType, NSControlTextEditingDelegate, NSScrollView,
    NSTableColumn, NSTableColumnResizingOptions, NSTableView, NSTableViewColumnAutoresizingStyle,
    NSTableViewDataSource, NSTableViewDelegate, NSView,
};
use objc2_foundation::{
    NSMutableIndexSet, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
};

thread_local! {
    /// Rows of each live list. An arena slot can be reused after its node is
    /// destroyed, so `create` starts the entry empty; destroyed widgets leave
    /// an inert entry behind, for there is no destroy hook in the contract.
    static LIST_ITEMS: RefCell<HashMap<EltId, Vec<String>>> = RefCell::new(HashMap::new());
}

/// Instance data of the table's data source and delegate: the backend to
/// re-enter and the node whose rows/selection are being handled.
struct ListBoxIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl ListBoxIvars {
    fn new(backend: *mut AppKitBackend, id: EltId) -> Self {
        Self {
            backend: Cell::new(backend as usize),
            id,
        }
    }

    fn with(&self, f: impl FnOnce(&mut AppKitBackend, EltId)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) }, self.id);
    }
}

define_class!(
    /// Supplies the rows of one list and reports a click as a selection change.
    // SAFETY: the protocols require main-thread-only use, which the class
    // declares; the ivars are an integer and an id, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ListBoxIvars]
    struct ListBoxTarget;

    impl ListBoxTarget {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table_view: &NSTableView) -> isize {
            let id = self.ivars().id;
            LIST_ITEMS.with(|items| {
                items
                    .borrow()
                    .get(&id)
                    .map_or(0, |rows| rows.len() as isize)
            })
        }

        #[unsafe(method_id(tableView:objectValueForTableColumn:row:))]
        fn object_value(
            &self,
            _table_view: &NSTableView,
            _table_column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<AnyObject>> {
            (|| {
                let id = self.ivars().id;
                let row = usize::try_from(row).ok()?;
                LIST_ITEMS.with(|items| {
                    let items = items.borrow();
                    let text = items.get(&id)?.get(row)?;
                    let string = support::ns_string(text);
                    // The table only needs an object it can put in a cell;
                    // every string it gets from here is an `NSString`.
                    Some(unsafe { Retained::cast_unchecked(string) })
                })
            })()
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, notification: &NSNotification) {
            let Some(object) = notification.object() else {
                return;
            };
            let table: Retained<NSTableView> = unsafe { Retained::cast_unchecked(object) };
            let row = table.selectedRow();
            // Clicking below the last row clears the selection; Qt reports
            // nothing for that, and so does this port.
            if row < 0 {
                return;
            }
            self.ivars().with(|backend, id| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(id, Event::SelectionChanged(vec![row as usize]));
            });
        }
    }

    unsafe impl NSObjectProtocol for ListBoxTarget {}
    unsafe impl NSControlTextEditingDelegate for ListBoxTarget {}
    unsafe impl NSTableViewDelegate for ListBoxTarget {}
    unsafe impl NSTableViewDataSource for ListBoxTarget {}
);

impl ListBoxTarget {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(ListBoxIvars::new(backend, id));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    LIST_ITEMS.with(|items| {
        items.borrow_mut().insert(id, Vec::new());
    });

    let mtm = backend.mtm();
    let scroll = NSScrollView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0)),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setBorderType(NSBorderType::BezelBorder);
    scroll.setDrawsBackground(true);
    scroll.setAutohidesScrollers(true);

    let table = NSTableView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0)),
    );
    // A list has no header and one selection, like `QListWidget`'s defaults.
    table.setHeaderView(None);
    table.setAllowsMultipleSelection(false);
    table.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);

    let column = NSTableColumn::initWithIdentifier(mtm.alloc(), &support::ns_string("items"));
    column.setResizingMask(NSTableColumnResizingOptions::AutoresizingMask);
    column.setWidth(240.0);
    table.addTableColumn(&column);
    table.setColumnAutoresizingStyle(
        NSTableViewColumnAutoresizingStyle::UniformColumnAutoresizingStyle,
    );

    let target = ListBoxTarget::new(mtm, backend as *mut AppKitBackend, id);
    unsafe {
        table.setDataSource(Some(ProtocolObject::from_ref(&*target)));
        table.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    }
    backend.retain_target(id, target);

    scroll.setDocumentView(Some(&table));
    parent.addSubview(&scroll);
    Retained::into_super(scroll)
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(scroll) = view.downcast_ref::<NSScrollView>() else {
        return false;
    };
    let Some(document) = scroll.documentView() else {
        return false;
    };
    let Some(table) = document.downcast_ref::<NSTableView>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Options, PropValue::Options(options)) => {
            LIST_ITEMS.with(|items| {
                items.borrow_mut().insert(id, options.clone());
            });
            // Dropping the old rows may move or clear the selection, which
            // would otherwise be reported as a user click.
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            table.reloadData();
            backend.suppress_echo = previous;
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let indexes = NSMutableIndexSet::indexSet();
            for row in rows {
                indexes.addIndex(*row);
            }
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            table.selectRowIndexes_byExtendingSelection(&indexes, false);
            backend.suppress_echo = previous;
            true
        }
        _ => false,
    }
}
