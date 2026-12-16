use super::header_view::*;
use super::object::*;
use super::scroll_bar::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QTableWidget {
    _data: [u8; SIZEOF_QTABLEWIDGET],
}

#[repr(C, align(8))]
pub struct QTableWidgetItem {
    _data: [u8; SIZEOF_QTABLEWIDGETITEM],
}

/// QTableWidgetSelectionRange(top, left, bottom, right) — a trivial 4-int
/// value type with an inline constructor, so we build it field-wise.
#[repr(C)]
pub struct QTableWidgetSelectionRange {
    pub top: c_int,
    pub left: c_int,
    pub bottom: c_int,
    pub right: c_int,
}

/// Connect a QTableWidget's itemSelectionChanged() signal (zero-arg).
pub unsafe fn connect_selection_changed<F: Fn() + 'static>(table: *mut QTableWidget, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTableWidget_itemSelectionChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        table as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        table as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTableWidget's cellPressed(int,int) signal to a Rust closure.
pub unsafe fn connect_cell_pressed<F: Fn(c_int, c_int) + 'static>(table: *mut QTableWidget, f: F) {
    let slot_obj = make_slot_object_i2(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTableWidget_cellPressed as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        table as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        table as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTableWidget's customContextMenuRequested(const QPoint&) signal
/// (inherited from QWidget). The closure receives the point's (x, y) in the
/// widget's coordinates. Requires the widget's context-menu policy to be
/// Qt::CustomContextMenu — enum value **3**, not 1 (which is DefaultContextMenu
/// and routes to contextMenuEvent() without ever emitting this signal). Uses
/// the P1 pointer slot (the QPoint arrives by reference) and the table's own
/// staticMetaObject for signal-index resolution.
pub unsafe fn connect_custom_context_menu<F: Fn(c_int, c_int) + 'static>(
    widget: *mut c_void,
    f: F,
) {
    let slot_obj = make_slot_object_p1(move |p: *const c_void| {
        if !p.is_null() {
            let pt = &*(p as *const QPoint);
            f(pt.x, pt.y);
        }
    });
    let signal_ptr = MemberFnPtr {
        ptr: QWidget_customContextMenuRequested as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        widget as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        widget as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTableWidget's cellDoubleClicked(int,int) signal to a Rust
/// closure. Verbatim copy of `connect_cell_pressed` with the signal ptr swapped.
pub unsafe fn connect_cell_double_clicked<F: Fn(c_int, c_int) + 'static>(
    table: *mut QTableWidget,
    f: F,
) {
    let slot_obj = make_slot_object_i2(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTableWidget_cellDoubleClicked as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        table as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        table as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // QTableWidget / QListWidget / QPlainTextEdit all inherit their hints here.
    #[link_name = "_ZNK19QAbstractScrollArea8sizeHintEv"]
    pub fn QAbstractScrollArea_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK19QAbstractScrollArea15minimumSizeHintEv"]
    pub fn QAbstractScrollArea_minimumSizeHint(this: *const c_void) -> QSize;

    // QTableView::rowAt(int y) const — maps a y coordinate to a row index, or
    // -1 if none (empty area below the last row).
    #[link_name = "_ZNK10QTableView5rowAtEi"]
    pub fn QTableView_rowAt(this: *const c_void, y: c_int) -> c_int;

    // ---- QTableWidget ----
    // QTableWidget(int rows, int columns, QWidget* parent = nullptr)
    #[link_name = "_ZN12QTableWidgetC1EiiP7QWidget"]
    pub fn QTableWidget_init(
        this: *mut QTableWidget,
        rows: c_int,
        columns: c_int,
        parent: *mut QWidget,
    );

    #[link_name = "_ZN12QTableWidgetD1Ev"]
    pub fn QTableWidget_destroy(this: *mut QTableWidget);

    // QTableWidget::setItem(int row, int column, QTableWidgetItem* item)
    #[link_name = "_ZN12QTableWidget7setItemEiiP16QTableWidgetItem"]
    pub fn QTableWidget_setItem(
        this: *mut QTableWidget,
        row: c_int,
        column: c_int,
        item: *mut QTableWidgetItem,
    );

    // QTableWidget::setHorizontalHeaderItem(int column, QTableWidgetItem* item)
    #[link_name = "_ZN12QTableWidget23setHorizontalHeaderItemEiP16QTableWidgetItem"]
    pub fn QTableWidget_setHorizontalHeaderItem(
        this: *mut QTableWidget,
        column: c_int,
        item: *mut QTableWidgetItem,
    );

    // QTableWidget::setRowCount(int)
    #[link_name = "_ZN12QTableWidget11setRowCountEi"]
    pub fn QTableWidget_setRowCount(this: *mut QTableWidget, rows: c_int);

    // QTableWidget::setColumnCount(int)
    #[link_name = "_ZN12QTableWidget14setColumnCountEi"]
    pub fn QTableWidget_setColumnCount(this: *mut QTableWidget, cols: c_int);

    // QTableWidget::clearContents()
    #[link_name = "_ZN12QTableWidget13clearContentsEv"]
    pub fn QTableWidget_clearContents(this: *mut QTableWidget);

    // QTableWidget::insertRow(int)
    #[link_name = "_ZN12QTableWidget9insertRowEi"]
    pub fn QTableWidget_insertRow(this: *mut QTableWidget, row: c_int);

    // QTableWidget::takeItem(int row, int column) -> QTableWidgetItem* — removes
    // and returns the item without deleting it, so replacing a text cell with a
    // cell widget can free the item on our side.
    #[link_name = "_ZN12QTableWidget8takeItemEii"]
    pub fn QTableWidget_takeItem(
        this: *mut QTableWidget,
        row: c_int,
        column: c_int,
    ) -> *mut QTableWidgetItem;

    // QTableWidget::setCellWidget(int row, int col, QWidget*)
    #[link_name = "_ZN12QTableWidget13setCellWidgetEiiP7QWidget"]
    pub fn QTableWidget_setCellWidget(
        this: *mut QTableWidget,
        row: c_int,
        col: c_int,
        widget: *mut QWidget,
    );

    // QTableWidget::cellWidget(int row, int col) const -> QWidget*
    // Used to write a changed checkbox-column Collection<bool> back into the
    // live per-cell QCheckBox without rebuilding the row.
    #[link_name = "_ZNK12QTableWidget10cellWidgetEii"]
    pub fn QTableWidget_cellWidget(
        this: *const QTableWidget,
        row: c_int,
        col: c_int,
    ) -> *mut QWidget;

    // QTableWidget::item(int, int) const -> QTableWidgetItem*
    #[link_name = "_ZNK12QTableWidget4itemEii"]
    pub fn QTableWidget_item(
        this: *const QTableWidget,
        row: c_int,
        col: c_int,
    ) -> *mut QTableWidgetItem;

    // QTableWidget::scrollToItem(const QTableWidgetItem*, QAbstractItemView::ScrollHint)
    // hint 0 = EnsureVisible. Scrolls a programmatically-selected row into view.
    #[link_name = "_ZN12QTableWidget12scrollToItemEPK16QTableWidgetItemN17QAbstractItemView10ScrollHintE"]
    pub fn QTableWidget_scrollToItem(
        this: *mut QTableWidget,
        item: *const QTableWidgetItem,
        hint: c_int,
    );

    // QTableWidgetItem::isSelected() const
    #[link_name = "_ZNK16QTableWidgetItem10isSelectedEv"]
    pub fn QTableWidgetItem_isSelected(this: *const QTableWidgetItem) -> bool;

    // QTableWidget::setRangeSelected(const QTableWidgetSelectionRange&, bool)
    #[link_name = "_ZN12QTableWidget16setRangeSelectedERK26QTableWidgetSelectionRangeb"]
    pub fn QTableWidget_setRangeSelected(
        this: *mut QTableWidget,
        range: *const QTableWidgetSelectionRange,
        select: bool,
    );

    // QAbstractItemView::clearSelection()
    #[link_name = "_ZN17QAbstractItemView14clearSelectionEv"]
    pub fn QAbstractItemView_clearSelection(this: *mut c_void);

    // QAbstractItemView::setTextElideMode(Qt::TextElideMode)
    #[link_name = "_ZN17QAbstractItemView16setTextElideModeEN2Qt13TextElideModeE"]
    pub fn QAbstractItemView_setTextElideMode(this: *mut c_void, mode: c_int);

    // QTableWidget::rowCount() const -> int
    #[link_name = "_ZNK12QTableWidget8rowCountEv"]
    pub fn QTableWidget_rowCount(this: *const QTableWidget) -> c_int;

    // QTableWidget::columnCount() const -> int
    #[link_name = "_ZNK12QTableWidget11columnCountEv"]
    pub fn QTableWidget_columnCount(this: *const QTableWidget) -> c_int;

    // QTableWidget::currentRow() const -> int. `-1` when nothing is current, which
    // is what `itemSelectionChanged` reports through: the signal carries no argument.
    #[link_name = "_ZNK12QTableWidget10currentRowEv"]
    pub fn QTableWidget_currentRow(this: *const QTableWidget) -> c_int;

    // QTableWidget::itemSelectionChanged() signal
    #[link_name = "_ZN12QTableWidget20itemSelectionChangedEv"]
    pub fn QTableWidget_itemSelectionChanged(this: *mut c_void);

    // QTableView::horizontalHeader() const -> QHeaderView*
    #[link_name = "_ZNK10QTableView16horizontalHeaderEv"]
    pub fn QTableView_horizontalHeader(this: *const QTableWidget) -> *mut QHeaderView;

    // QTableView::verticalHeader() const -> QHeaderView*
    #[link_name = "_ZNK10QTableView14verticalHeaderEv"]
    pub fn QTableView_verticalHeader(this: *const QTableWidget) -> *mut QHeaderView;

    // QTableView::setShowGrid(bool) — qBittorrent's transfer/filter lists draw
    // their own row backgrounds, not a grid.
    #[link_name = "_ZN10QTableView11setShowGridEb"]
    pub fn QTableView_setShowGrid(this: *mut QTableWidget, show: bool);

    // QTableView::setWordWrap(bool) — with wrapping on, an elided cell backs off
    // to a word boundary ("Stalled ..."), not the character boundary qBittorrent
    // shows ("Stalled Do...").
    #[link_name = "_ZN10QTableView11setWordWrapEb"]
    pub fn QTableView_setWordWrap(this: *mut QTableWidget, on: bool);

    // QTableWidget::setRowHeight(int row, int height)
    #[link_name = "_ZN10QTableView12setRowHeightEii"]
    pub fn QTableWidget_setRowHeight(this: *mut QTableWidget, row: c_int, height: c_int);

    // QTableView::setColumnWidth(int column, int width)
    #[link_name = "_ZN10QTableView14setColumnWidthEii"]
    pub fn QTableView_setColumnWidth(this: *mut QTableWidget, column: c_int, width: c_int);

    // QTableView::columnWidth(int) const
    #[link_name = "_ZNK10QTableView11columnWidthEi"]
    pub fn QTableView_columnWidth(this: *const QTableWidget, column: c_int) -> c_int;

    // QTableView::rowHeight(int) const
    #[link_name = "_ZNK10QTableView9rowHeightEi"]
    pub fn QTableView_rowHeight(this: *const QTableWidget, row: c_int) -> c_int;

    // QTableView::columnViewportPosition(int) const
    #[link_name = "_ZNK10QTableView22columnViewportPositionEi"]
    pub fn QTableView_columnViewportPosition(
        this: *const QTableWidget,
        column: c_int,
    ) -> c_int;

    // QTableView::rowViewportPosition(int) const
    #[link_name = "_ZNK10QTableView19rowViewportPositionEi"]
    pub fn QTableView_rowViewportPosition(this: *const QTableWidget, row: c_int) -> c_int;

    // QAbstractScrollArea::verticalScrollBar() / horizontalScrollBar()
    #[link_name = "_ZNK19QAbstractScrollArea17verticalScrollBarEv"]
    pub fn QAbstractScrollArea_verticalScrollBar(this: *const c_void) -> *mut QScrollBar;

    #[link_name = "_ZNK19QAbstractScrollArea19horizontalScrollBarEv"]
    pub fn QAbstractScrollArea_horizontalScrollBar(this: *const c_void) -> *mut QScrollBar;

    // QTableView::resizeColumnToContents(int column) — size a column to its
    // widest cell/header (mirrors the original qhostman's resizeColumnsToContents).
    #[link_name = "_ZN10QTableView22resizeColumnToContentsEi"]
    pub fn QTableView_resizeColumnToContents(this: *mut QTableWidget, column: c_int);

    // QAbstractScrollArea::viewport() const — the area left for content once the
    // frame and the scrollbars have taken theirs, which is the width a table's
    // columns actually have to divide. `QWidget::width()` is inline in the header
    // and exports no symbol, so its size comes from `contentsRect` instead.
    #[link_name = "_ZNK19QAbstractScrollArea8viewportEv"]
    pub fn QAbstractScrollArea_viewport(this: *const c_void) -> *mut QWidget;

    // QAbstractScrollArea::setHorizontalScrollBarPolicy(Qt::ScrollBarPolicy) — the
    // weighted columns are cut to the width there is, so a horizontal scrollbar can
    // only ever be Qt disagreeing with us by a rounding pixel. Told never to show it.
    #[link_name = "_ZN19QAbstractScrollArea28setHorizontalScrollBarPolicyEN2Qt15ScrollBarPolicyE"]
    pub fn QAbstractScrollArea_setHorizontalScrollBarPolicy(this: *mut c_void, policy: c_int);

    // QAbstractScrollArea::setVerticalScrollBarPolicy(Qt::ScrollBarPolicy) —
    // always-off is what hides the bar for a table declared `scrollbar="false"`.
    #[link_name = "_ZN19QAbstractScrollArea26setVerticalScrollBarPolicyEN2Qt15ScrollBarPolicyE"]
    pub fn QAbstractScrollArea_setVerticalScrollBarPolicy(this: *mut c_void, policy: c_int);

    // QTableWidget::removeRow(int)
    #[link_name = "_ZN12QTableWidget9removeRowEi"]
    pub fn QTableWidget_removeRow(this: *mut QTableWidget, row: c_int);

    // ---- QTableWidgetItem ----
    // QTableWidgetItem(const QString& text, int type = 0)
    #[link_name = "_ZN16QTableWidgetItemC1ERK7QStringi"]
    pub fn QTableWidgetItem_init(
        this: *mut QTableWidgetItem,
        text: *const QString,
        item_type: c_int,
    );

    #[link_name = "_ZN16QTableWidgetItemD1Ev"]
    pub fn QTableWidgetItem_destroy(this: *mut QTableWidgetItem);

    // QTableWidgetItem::setData(int role, const QVariant& value). The individual
    // setters (setText, setIcon, …) are header-inline and export no symbol; they
    // all forward to this one.
    #[link_name = "_ZN16QTableWidgetItem7setDataEiRK8QVariant"]
    pub fn QTableWidgetItem_setData(
        this: *mut QTableWidgetItem,
        role: c_int,
        value: *const QVariant,
    );

    // ---- QVariant ----
    #[link_name = "_ZN8QVariantC1ERK7QString"]
    pub fn QVariant_initString(this: *mut QVariant, value: *const QString);
    #[link_name = "_ZN8QVariantC1Ei"]
    pub fn QVariant_initInt(this: *mut QVariant, value: c_int);
    #[link_name = "_ZN8QVariantC1EiPKv"]
    pub fn QVariant_initTyped(this: *mut QVariant, type_id: c_int, value: *const c_void);
    #[link_name = "_ZN8QVariantD1Ev"]
    pub fn QVariant_destroy(this: *mut QVariant);

    // ---- QAbstractItemView (base class methods) ----
    // setEditTriggers(EditTriggers) — pass 0 for NoEditTriggers (read-only)
    #[link_name = "_ZN17QAbstractItemView15setEditTriggersE6QFlagsINS_11EditTriggerEE"]
    pub fn QAbstractItemView_setEditTriggers(this: *mut c_void, triggers: c_int);

    // setSelectionBehavior(SelectionBehavior)
    // SelectItems=0, SelectRows=1, SelectColumns=2
    #[link_name = "_ZN17QAbstractItemView20setSelectionBehaviorENS_17SelectionBehaviorE"]
    pub fn QAbstractItemView_setSelectionBehavior(this: *mut c_void, behavior: c_int);

    // setSelectionMode(SelectionMode)
    // NoSelection=0, SingleSelection=1, MultiSelection=2
    #[link_name = "_ZN17QAbstractItemView16setSelectionModeENS_13SelectionModeE"]
    pub fn QAbstractItemView_setSelectionMode(this: *mut c_void, mode: c_int);

    // QTableWidget::cellPressed(int row, int col) signal address
    #[link_name = "_ZN12QTableWidget11cellPressedEii"]
    pub fn QTableWidget_cellPressed(this: *mut c_void, row: c_int, col: c_int);

    // QTableWidget::cellDoubleClicked(int row, int col) signal address
    #[link_name = "_ZN12QTableWidget17cellDoubleClickedEii"]
    pub fn QTableWidget_cellDoubleClicked(this: *mut c_void, r: c_int, c: c_int);

    // QTableWidget::staticMetaObject
    #[link_name = "_ZN12QTableWidget16staticMetaObjectE"]
    pub static QTableWidget_staticMetaObject: QMetaObject;

    /// Inset a cell widget's contents by Qt's default item-view cell padding.
    pub fn rsf_qt_set_cell_padding(widget: *mut c_void);
}
