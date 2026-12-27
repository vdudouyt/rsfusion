//! `<Table>` — a `UIScrollView` around a native document grid.
//!
//! UIKit has no multi-column table, and cell widgets (`SetCell`) have to keep
//! their `EltId` identity while being placed inside a row. The table is
//! therefore a `UIScrollView` whose document view is a plain `UIView` holding a
//! pinned header strip, one row `UIView` per model row, one cell `UIView` per
//! column, and the native widgets placed in cells. Because the cell widgets are
//! subviews of the document, they scroll with the rows automatically; the
//! scroll view only has to clamp the content size and pin the header vertically.
//!
//! Columns arrive under `Tabs`/`Rows` as `[name, weight, width?, align?]` rows,
//! matching the AppKit port. Weighted columns divide the viewport width; when
//! fixed widths do not fit, the document grows and the scroll view scrolls
//! horizontally. Cell strings accept the same `\u{1}key=value;…\u{2}text`
//! decoration markup as the Qt/AppKit table.
//!
//! Taps, double taps and long presses are gesture recognizers on the scroll
//! view (not on individual labels), with `cancelsTouchesInView = false` so
//! scrolling and native controls in cells keep working. Every callback body is
//! wrapped in `guard_callback` so a Rust panic never unwinds into Objective-C.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use super::grid::{self, HEADER_HEIGHT};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    NSTextAlignment, UIColor, UIControl, UIGestureRecognizer, UIGestureRecognizerDelegate,
    UIGestureRecognizerState, UILongPressGestureRecognizer, UIScrollView,
    UIScrollViewContentInsetAdjustmentBehavior, UIScrollViewDelegate, UITapGestureRecognizer,
    UITouch, UIView, UIViewAutoresizing,
};

/// One column's declaration. Kept here because the native views only store
/// their resulting frames; the weight and alignment survive until the next
/// refit.
#[derive(Clone, PartialEq, Eq)]
struct ColumnSpec {
    title: String,
    weight: i32,
    /// A fixed width in points, or 0 for "take a share of the leftovers".
    width: i32,
    align: NSTextAlignment,
}

/// Everything about a table that is not already in the native view hierarchy.
struct TableState {
    rows: Vec<Vec<String>>,
    columns: Vec<ColumnSpec>,
    /// The rows the program last asked for, or the user selected, kept so a
    /// refill can restore them.
    selection: Vec<usize>,
    row_height: f64,
    word_wrap: bool,
    show_grid: bool,
    header: bool,
    no_selection: bool,
    scrollbar: bool,
    /// Table-level colours from `fgcolor=`/`bgcolor=`; cell markup overrides
    /// them per cell.
    fg: Option<Color>,
    bg: Option<Color>,
    /// Native widgets placed in cells, keyed by `(row, column)`.
    cells: HashMap<(usize, usize), EltId>,
    /// Per-row heights carried by a cell's `rowheight=` markup.
    row_height_overrides: HashMap<usize, i32>,
    document: Option<Retained<UIView>>,
    header_view: Option<Retained<UIView>>,
    row_views: Vec<Retained<UIView>>,
    widths: Vec<i32>,
    doc_width: f64,
}

impl Default for TableState {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            columns: Vec::new(),
            selection: Vec::new(),
            // Apple's 44pt touch target leaves room for cell labels and the
            // native controls (buttons, progress bars) demos put in cells.
            row_height: 44.0,
            word_wrap: true,
            show_grid: true,
            header: true,
            no_selection: false,
            scrollbar: true,
            fg: None,
            bg: None,
            cells: HashMap::new(),
            row_height_overrides: HashMap::new(),
            document: None,
            header_view: None,
            row_views: Vec::new(),
            widths: Vec::new(),
            doc_width: 0.0,
        }
    }
}

thread_local! {
    /// One entry per live table. An arena slot can be reused after its node is
    /// destroyed, so `create` starts the entry fresh; destroyed widgets remove
    /// theirs in the backend's destroy hook.
    static TABLES: RefCell<HashMap<EltId, TableState>> = RefCell::new(HashMap::new());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut TableState) -> R) -> R {
    TABLES.with(|tables| f(tables.borrow_mut().entry(id).or_default()))
}

struct TableTargetIvars {
    context: CallbackContext,
    id: EltId,
}

define_class!(
    /// Gesture target and scroll delegate of one table.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives gestures/delegates on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TableTargetIvars]
    struct TableTarget;

    impl TableTarget {
        #[unsafe(method(rowTapped:))]
        fn row_tapped(&self, sender: &UITapGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| self.handle_tap(sender, false));
        }

        #[unsafe(method(rowDoubleTapped:))]
        fn row_double_tapped(&self, sender: &UITapGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| self.handle_tap(sender, true));
        }

        #[unsafe(method(rowLongPressed:))]
        fn row_long_pressed(&self, sender: &UILongPressGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                if sender.state() != UIGestureRecognizerState::Began {
                    return;
                }
                let Some(view) = sender.view() else {
                    return;
                };
                let Some(scroll) = view.downcast_ref::<UIScrollView>() else {
                    return;
                };
                let point = sender.locationInView(Some(&*view));
                let offset = scroll.contentOffset();
                let id = self.ivars().id;
                let row = TABLES.with(|tables| {
                    let tables = tables.borrow();
                    let state = tables.get(&id)?;
                    if state.header
                        && point.y >= offset.y
                        && point.y < offset.y + HEADER_HEIGHT
                    {
                        return None;
                    }
                    hit_row(state, point.y)
                });
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_event(
                        id,
                        Event::ContextMenuRequest {
                            row,
                            x: Some(point.x.round() as i32),
                            y: Some(point.y.round() as i32),
                        },
                    );
                });
            });
        }
    }

    unsafe impl UIScrollViewDelegate for TableTarget {
        #[unsafe(method(scrollViewDidScroll:))]
        fn scroll_view_did_scroll(&self, scroll_view: &UIScrollView) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                pin_header(self.ivars().id, scroll_view);
            });
        }
    }

    unsafe impl UIGestureRecognizerDelegate for TableTarget {
        #[unsafe(method(gestureRecognizer:shouldReceiveTouch:))]
        fn should_receive_touch(
            &self,
            _recognizer: &UIGestureRecognizer,
            touch: &UITouch,
        ) -> bool {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(|| true, || {
                // Let native controls placed in cells (buttons, switches,
                // sliders, ...) handle their own taps instead of also selecting
                // the row underneath.
                let mut view = touch.view();
                while let Some(current) = view {
                    if current.downcast_ref::<UIControl>().is_some() {
                        return false;
                    }
                    view = current.superview();
                }
                true
            })
        }
    }

    unsafe impl NSObjectProtocol for TableTarget {}
);

impl TableTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TableTargetIvars {
            context: CallbackContext::new(backend),
            id,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    fn clear_backend(&self) {
        self.ivars().context.clear();
    }

    fn handle_tap(&self, sender: &UITapGestureRecognizer, double: bool) {
        let Some(view) = sender.view() else {
            return;
        };
        let Some(scroll) = view.downcast_ref::<UIScrollView>() else {
            return;
        };
        let point = sender.locationInView(Some(&*view));
        let offset = scroll.contentOffset();
        let id = self.ivars().id;

        enum TapTarget {
            Header(Option<usize>),
            Row(Option<usize>),
        }

        let target = TABLES.with(|tables| {
            let tables = tables.borrow();
            let state = tables.get(&id)?;
            if state.header && point.y >= offset.y && point.y < offset.y + HEADER_HEIGHT {
                return Some(TapTarget::Header(header_column_at(state, point.x)));
            }
            Some(TapTarget::Row(hit_row(state, point.y)))
        });
        let Some(target) = target else {
            return;
        };

        match target {
            TapTarget::Header(Some(column)) => {
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_event(id, Event::HeaderClicked(column));
                });
            }
            TapTarget::Header(None) => {}
            TapTarget::Row(Some(row)) => {
                let Some(echoing) = self.ivars().context.with(|backend| backend.is_echoing())
                else {
                    return;
                };
                if echoing {
                    return;
                }
                // AppKit's table reports the press before the selection change
                // its `super mouseDown:` makes; a double-click reports the
                // second press as RowClicked followed by RowDoubleClicked.
                self.ivars().context.with(|backend| {
                    backend.fire_event(id, Event::RowClicked(row));
                    if double {
                        backend.fire_event(id, Event::RowDoubleClicked(row));
                    }
                });
                // The row callback can rebuild or destroy the table; re-read
                // the current selection/no-selection state before deciding.
                let current = TABLES.with(|tables| {
                    let tables = tables.borrow();
                    let state = tables.get(&id)?;
                    if row >= state.rows.len() {
                        return None;
                    }
                    Some((state.selection.clone(), state.no_selection))
                });
                let Some((current, no_selection)) = current else {
                    return;
                };
                let rows = vec![row];
                if !no_selection && current != rows {
                    let applied = TABLES.with(|tables| {
                        let mut tables = tables.borrow_mut();
                        let Some(state) = tables.get_mut(&id) else {
                            return false;
                        };
                        if row >= state.rows.len() || state.no_selection {
                            return false;
                        }
                        state.selection = rows.clone();
                        true
                    });
                    if applied {
                        update_row_selection(id);
                        self.ivars().context.with(|backend| {
                            if backend.is_echoing() {
                                return;
                            }
                            backend.fire_event(id, Event::SelectionChanged(rows));
                        });
                    }
                }
            }
            TapTarget::Row(None) => {}
        }
    }
}

targets::impl_backend_callback!(TableTarget);

fn parse_columns(columns: &[Vec<String>]) -> Vec<ColumnSpec> {
    columns
        .iter()
        .map(|column| ColumnSpec {
            title: column.first().cloned().unwrap_or_default(),
            weight: column
                .get(1)
                .and_then(|weight| weight.trim().parse().ok())
                .unwrap_or(1),
            width: column
                .get(2)
                .and_then(|width| width.trim().parse().ok())
                .filter(|width| *width > 0)
                .unwrap_or(0),
            align: grid::parse_alignment(column.get(3).map(String::as_str)),
        })
        .collect()
}

/// Divide the viewport width among the columns and report the document width
/// they need. Mirrors the AppKit table exactly: fixed widths are held, weighted
/// columns share the remainder, and a total wider than the viewport becomes the
/// document width so the table scrolls sideways.
fn column_widths(specs: &[ColumnSpec], usable: i32) -> (Vec<i32>, i32) {
    if specs.is_empty() || usable <= 0 {
        return (vec![0; specs.len()], 0);
    }
    let has_fixed = specs.iter().any(|spec| spec.width > 0);
    if !has_fixed {
        let weights: Vec<i32> = specs.iter().map(|spec| spec.weight).collect();
        return (crate::layout::column_widths(&weights, usable), usable);
    }

    let mut widths: Vec<i32> = specs.iter().map(|spec| spec.width.max(0)).collect();
    let fixed_total: i32 = widths.iter().sum();
    let flexible: Vec<usize> = specs
        .iter()
        .enumerate()
        .filter(|(_, spec)| spec.width <= 0)
        .map(|(i, _)| i)
        .collect();

    if !flexible.is_empty() {
        let remaining = (usable - fixed_total).max(0);
        if remaining > 0 {
            let weights: Vec<i32> = flexible.iter().map(|&i| specs[i].weight).collect();
            for (slot, width) in crate::layout::column_widths(&weights, remaining)
                .into_iter()
                .enumerate()
            {
                widths[flexible[slot]] = width;
            }
        } else {
            for &i in &flexible {
                widths[i] = 100;
            }
        }
    }

    let mut total: i32 = widths.iter().sum();
    if total <= usable {
        if let Some(last) = widths.len().checked_sub(1) {
            widths[last] += usable - total;
        }
        total = usable;
    }
    (widths, total)
}

fn row_height_for(state: &TableState, row: usize) -> f64 {
    state
        .row_height_overrides
        .get(&row)
        .map_or(state.row_height, |height| (*height).max(0) as f64)
        .max(0.0)
}

fn hit_row(state: &TableState, doc_y: f64) -> Option<usize> {
    let header = if state.header { HEADER_HEIGHT } else { 0.0 };
    if doc_y < header {
        return None;
    }
    let mut y = header;
    for row in 0..state.rows.len() {
        let height = row_height_for(state, row);
        if height > 0.0 && doc_y >= y && doc_y < y + height {
            return Some(row);
        }
        y += height;
    }
    None
}

fn header_column_at(state: &TableState, doc_x: f64) -> Option<usize> {
    let mut x = 0.0;
    for (index, width) in state.widths.iter().enumerate() {
        let width = (*width).max(0) as f64;
        if width > 0.0 && doc_x >= x && doc_x < x + width {
            return Some(index);
        }
        x += width;
    }
    None
}

fn is_direct_subview(view: &UIView, parent: &UIView) -> bool {
    match view.superview() {
        Some(superview) => {
            Retained::as_ptr(&superview) as usize == parent as *const UIView as usize
        }
        None => false,
    }
}

/// Everything `layout_table` needs, cloned out of the side table so building
/// UIKit views never holds a `RefCell` borrow.
struct LayoutData {
    rows: Vec<Vec<String>>,
    columns: Vec<ColumnSpec>,
    selection: Vec<usize>,
    row_height: f64,
    row_height_overrides: HashMap<usize, i32>,
    word_wrap: bool,
    show_grid: bool,
    header: bool,
    scrollbar: bool,
    no_selection: bool,
    fg: Option<Color>,
    bg: Option<Color>,
    cells: HashMap<(usize, usize), EltId>,
    document: Retained<UIView>,
    header_view: Retained<UIView>,
    old_rows: Vec<Retained<UIView>>,
}

fn take_layout_data(id: EltId) -> Option<LayoutData> {
    TABLES.with(|tables| {
        let mut tables = tables.borrow_mut();
        let state = tables.get_mut(&id)?;
        let document = state.document.clone()?;
        let header_view = state.header_view.clone()?;
        Some(LayoutData {
            rows: state.rows.clone(),
            columns: state.columns.clone(),
            selection: state.selection.clone(),
            row_height: state.row_height,
            row_height_overrides: state.row_height_overrides.clone(),
            word_wrap: state.word_wrap,
            show_grid: state.show_grid,
            header: state.header,
            scrollbar: state.scrollbar,
            no_selection: state.no_selection,
            fg: state.fg,
            bg: state.bg,
            cells: state.cells.clone(),
            document,
            header_view,
            old_rows: std::mem::take(&mut state.row_views),
        })
    })
}

/// Recompute column widths, rebuild the header and rows, reposition native cell
/// widgets and reconcile the document/content size and scroll offset.
fn layout_table(backend: &IosBackend, id: EltId, scroll: &UIScrollView) {
    let Some(data) = take_layout_data(id) else {
        return;
    };
    for row_view in &data.old_rows {
        row_view.removeFromSuperview();
        super::super::retire_native_object(row_view.clone());
    }
    let mtm = backend.mtm();
    let viewport = scroll.bounds().size;
    let usable = viewport.width.max(0.0).round() as i32;
    let (widths, total_width) = column_widths(&data.columns, usable);
    let doc_width = (total_width.max(usable)).max(0) as f64;
    let header_height = if data.header { HEADER_HEIGHT } else { 0.0 };

    let mut row_bounds = Vec::with_capacity(data.rows.len());
    let mut y = header_height;
    for (row, _cells) in data.rows.iter().enumerate() {
        let height = data
            .row_height_overrides
            .get(&row)
            .map_or(data.row_height, |height| (*height).max(0) as f64)
            .max(0.0);
        row_bounds.push((y, height));
        y += height;
    }
    let doc_height = y.max(viewport.height.max(0.0)).max(0.0);
    let content_y = scroll.contentOffset().y;

    // Header strip: stays in the document (so it scrolls horizontally) and is
    // pinned vertically by the scroll delegate.
    data.header_view.setFrame(CGRect::new(
        CGPoint::new(0.0, content_y),
        CGSize::new(doc_width, header_height),
    ));
    data.header_view.setHidden(!data.header);
    if data.header {
        let labels: Vec<(String, NSTextAlignment)> = data
            .columns
            .iter()
            .map(|spec| (spec.title.clone(), spec.align))
            .collect();
        let widths_f: Vec<f64> = widths.iter().map(|width| (*width).max(0) as f64).collect();
        grid::rebuild_header(
            &data.header_view,
            mtm,
            &labels,
            &widths_f,
            doc_width,
            header_height,
            data.show_grid,
            data.fg,
            data.bg,
        );
    }

    let mut row_views = Vec::with_capacity(data.rows.len());
    for (row_index, row_cells) in data.rows.iter().enumerate() {
        let (row_y, row_height) = row_bounds
            .get(row_index)
            .copied()
            .unwrap_or((header_height, 0.0));
        let row_view = UIView::initWithFrame(
            mtm.alloc::<UIView>(),
            CGRect::new(CGPoint::new(0.0, row_y), CGSize::new(doc_width, row_height)),
        );
        row_view.setClipsToBounds(true);
        let selected = !data.no_selection && data.selection.contains(&row_index);
        if selected {
            row_view.setBackgroundColor(Some(&UIColor::secondarySystemFillColor()));
        } else if let Some(bg) = data.bg {
            row_view.setBackgroundColor(Some(&support::ui_color(bg)));
        }
        let mut x = 0.0;
        for (column_index, spec) in data.columns.iter().enumerate() {
            let column_width = widths.get(column_index).copied().unwrap_or(0).max(0) as f64;
            if column_width <= 0.0 {
                continue;
            }
            let raw = row_cells
                .get(column_index)
                .map(String::as_str)
                .unwrap_or("");
            let mut markup = grid::parse_cell_markup(raw);
            if data.cells.contains_key(&(row_index, column_index)) {
                // A native cell widget draws the cell; the label underneath
                // must not show its text around the widget's edges.
                markup.text.clear();
            }
            let cell = grid::make_cell(
                mtm,
                column_width,
                row_height,
                &markup,
                spec.align,
                data.word_wrap,
                0.0,
                data.fg,
            );
            cell.setFrame(CGRect::new(
                CGPoint::new(x, 0.0),
                CGSize::new(column_width, row_height),
            ));
            if data.show_grid {
                grid::add_cell_grid_lines(
                    &cell,
                    mtm,
                    column_width,
                    row_height,
                    column_index + 1 < data.columns.len(),
                    true,
                );
            }
            row_view.addSubview(&cell);
            x += column_width;
        }
        data.document.addSubview(&row_view);
        row_views.push(row_view);
    }

    // Native widgets in cells are direct document subviews, so they scroll with
    // it. Reparent them from the window content view on first placement, and
    // hide any whose cell no longer exists until a refill maps them again.
    for (&(row, column), &child) in &data.cells {
        let Some(child_view) = backend.widgets.get(&child).cloned() else {
            continue;
        };
        let placed = row_bounds.get(row).and_then(|&(row_y, row_height)| {
            let column_width = widths.get(column).copied().unwrap_or(0).max(0) as f64;
            if column_width <= 0.0 || row_height <= 0.0 {
                return None;
            }
            let cell_x: f64 = widths
                .iter()
                .take(column)
                .map(|width| (*width).max(0) as f64)
                .sum();
            const CELL_PADDING: f64 = 4.0;
            // Keep the inset inside both the column and the row so an
            // explicit small `rowheight=` never yields a frame overlapping its
            // neighbours or a negative size.
            let pad_x = CELL_PADDING.min(column_width / 4.0);
            let pad_y = CELL_PADDING.min(row_height / 4.0);
            Some(CGRect::new(
                CGPoint::new(cell_x + pad_x, row_y + pad_y),
                CGSize::new(
                    (column_width - 2.0 * pad_x).max(1.0),
                    (row_height - 2.0 * pad_y).max(1.0),
                ),
            ))
        });
        let Some(frame) = placed else {
            child_view.setHidden(true);
            continue;
        };
        if !is_direct_subview(&child_view, &data.document) {
            child_view.removeFromSuperview();
            data.document.addSubview(&child_view);
        }
        super::set_widget_frame(backend, child, &child_view, frame);
        child_view.setHidden(!backend.widget_effectively_visible(child));
        data.document.bringSubviewToFront(&child_view);
    }
    // Keep the pinned header above cell widgets when rows are rebuilt.
    data.document.bringSubviewToFront(&data.header_view);

    if let Some(bg) = data.bg {
        data.document
            .setBackgroundColor(Some(&support::ui_color(bg)));
    } else {
        data.document
            .setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    }
    let document_size = CGSize::new(doc_width, doc_height);
    data.document
        .setFrame(CGRect::new(CGPoint::ZERO, document_size));
    scroll.setContentSize(document_size);
    scroll.setShowsVerticalScrollIndicator(data.scrollbar);
    scroll.setShowsHorizontalScrollIndicator(data.scrollbar && doc_width > viewport.width + 0.5);

    let max_x = (doc_width - viewport.width.max(0.0)).max(0.0);
    let max_y = (doc_height - viewport.height.max(0.0)).max(0.0);
    let offset = scroll.contentOffset();
    let x = offset.x.clamp(0.0, max_x);
    let y = offset.y.clamp(0.0, max_y);
    if (x - offset.x).abs() > 0.5 || (y - offset.y).abs() > 0.5 {
        scroll.setContentOffset(CGPoint::new(x, y));
    }
    // Keep the pinned header at the final offset even if setContentOffset did
    // not invoke the delegate synchronously.
    if data.header {
        let offset = scroll.contentOffset();
        data.header_view.setFrame(CGRect::new(
            CGPoint::new(0.0, offset.y),
            CGSize::new(doc_width, header_height),
        ));
    }

    TABLES.with(|tables| {
        if let Some(state) = tables.borrow_mut().get_mut(&id) {
            state.row_views = row_views;
            state.widths = widths;
            state.doc_width = doc_width;
        }
    });
}

fn pin_header(id: EltId, scroll: &UIScrollView) {
    let header = TABLES.with(|tables| {
        let tables = tables.borrow();
        let state = tables.get(&id)?;
        if !state.header {
            return None;
        }
        state.header_view.clone()
    });
    if let Some(header) = header {
        let mut frame = header.frame();
        let y = scroll.contentOffset().y;
        if (frame.origin.y - y).abs() > 0.01 {
            frame.origin.y = y;
            header.setFrame(frame);
        }
    }
}

fn update_row_selection(id: EltId) {
    let data = TABLES.with(|tables| {
        let tables = tables.borrow();
        let state = tables.get(&id)?;
        Some((
            state.row_views.clone(),
            state.selection.clone(),
            state.no_selection,
            state.bg,
        ))
    });
    let Some((row_views, selection, no_selection, bg)) = data else {
        return;
    };
    for (index, row_view) in row_views.iter().enumerate() {
        let selected = !no_selection && selection.contains(&index);
        if selected {
            row_view.setBackgroundColor(Some(&UIColor::secondarySystemFillColor()));
        } else if let Some(bg) = bg {
            row_view.setBackgroundColor(Some(&support::ui_color(bg)));
        } else {
            row_view.setBackgroundColor(None);
        }
    }
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    // An arena slot can be reused after its node is destroyed, so start every
    // new table from a clean state.
    TABLES.with(|tables| {
        tables.borrow_mut().insert(id, TableState::default());
    });
    let mtm = backend.mtm();
    let scroll = UIScrollView::initWithFrame(
        mtm.alloc::<UIScrollView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    let scroll_view: &UIScrollView = &scroll;
    scroll_view
        .setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Never);
    scroll_view.setShowsVerticalScrollIndicator(true);
    scroll_view.setShowsHorizontalScrollIndicator(false);
    scroll_view.setAlwaysBounceVertical(true);
    scroll_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    scroll_view.setAutoresizingMask(UIViewAutoresizing::None);

    let document = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    document.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    scroll_view.addSubview(&document);
    let header = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::new(0.0, HEADER_HEIGHT)),
    );
    header.setClipsToBounds(true);
    document.addSubview(&header);
    TABLES.with(|tables| {
        if let Some(state) = tables.borrow_mut().get_mut(&id) {
            state.document = Some(document);
            state.header_view = Some(header);
        }
    });

    let target = TableTarget::new(mtm, backend as *mut IosBackend, id);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements the delegate protocol on the main thread; UIKit's
    // delegate property is weak.
    unsafe {
        scroll_view.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    }
    let target_object = &target;
    // SAFETY: each recognizer is retained by the scroll view and targets
    // `target`, which the backend retains for the widget's lifetime.
    let single = unsafe {
        UITapGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UITapGestureRecognizer>(),
            Some(target_object),
            Some(sel!(rowTapped:)),
        )
    };
    single.setNumberOfTapsRequired(1);
    single.setCancelsTouchesInView(false);
    single.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    let double = unsafe {
        UITapGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UITapGestureRecognizer>(),
            Some(target_object),
            Some(sel!(rowDoubleTapped:)),
        )
    };
    double.setNumberOfTapsRequired(2);
    double.setCancelsTouchesInView(false);
    double.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    single.requireGestureRecognizerToFail(&double);
    let long_press = unsafe {
        UILongPressGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UILongPressGestureRecognizer>(),
            Some(target_object),
            Some(sel!(rowLongPressed:)),
        )
    };
    long_press.setMinimumPressDuration(0.5);
    long_press.setCancelsTouchesInView(false);
    long_press.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    scroll_view.addGestureRecognizer(&single);
    scroll_view.addGestureRecognizer(&double);
    scroll_view.addGestureRecognizer(&long_press);
    super::register_gesture_recognizer(&single);
    super::register_gesture_recognizer(&double);
    super::register_gesture_recognizer(&long_press);
    backend.retain_target(id, target);

    parent.addSubview(&scroll);
    Retained::into_super(scroll)
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(scroll) = view.downcast_ref::<UIScrollView>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::Tabs, PropValue::Rows(columns)) => {
            let specs = parse_columns(columns);
            with_state(id, |state| state.columns = specs);
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::Rows, PropValue::Rows(rows)) => {
            with_state(id, |state| {
                state.rows = rows.clone();
                state.row_height_overrides = grid::collect_row_heights(rows);
            });
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            with_state(id, |state| state.selection = rows.clone());
            update_row_selection(id);
            backend.suppress_echo = previous;
            true
        }
        (PropKind::Header, PropValue::Bool(show)) => {
            with_state(id, |state| state.header = *show);
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::ShowGrid, PropValue::Bool(show)) => {
            with_state(id, |state| state.show_grid = *show);
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::WordWrap, PropValue::Bool(wrap)) => {
            with_state(id, |state| state.word_wrap = *wrap);
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::RowHeight, PropValue::Int(height)) => {
            let height = (*height).clamp(0, i32::MAX as i64) as f64;
            with_state(id, |state| {
                state.row_height = height;
                state.row_height_overrides = grid::collect_row_heights(&state.rows);
            });
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            with_state(id, |state| {
                state.fg = (*color != Color::Inherit).then_some(*color);
            });
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            with_state(id, |state| {
                state.bg = (*color != Color::Inherit).then_some(*color);
            });
            layout_table(backend, id, scroll);
            true
        }
        (PropKind::NoSelection, PropValue::Bool(no_selection)) => {
            with_state(id, |state| state.no_selection = *no_selection);
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            update_row_selection(id);
            backend.suppress_echo = previous;
            true
        }
        (PropKind::ScrollBar, PropValue::Bool(show)) => {
            with_state(id, |state| state.scrollbar = *show);
            scroll.setShowsVerticalScrollIndicator(*show);
            if !*show {
                scroll.setShowsHorizontalScrollIndicator(false);
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    _view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (200, 150),
        QueryKind::MinSizeHint => (80, 60),
    })
}

/// Called by the backend for `SetCell`: remember the child and (re)position it.
pub(super) fn set_cell(
    backend: &mut IosBackend,
    table: EltId,
    child: EltId,
    row: usize,
    column: usize,
) {
    let replaced = TABLES.with(|tables| {
        let mut tables = tables.borrow_mut();
        let state = tables.get_mut(&table)?;
        // Row renumbering sends SetCell again for a child that moved; drop the
        // stale old cell position so the widget is not laid out twice.
        state
            .cells
            .retain(|&position, &mut mapped| mapped != child || position == (row, column));
        Some(state.cells.insert((row, column), child))
    });
    let Some(replaced) = replaced else {
        return;
    };
    if let Some(old) = replaced {
        if old != child {
            if let Some(view) = backend.widgets.get(&old).cloned() {
                view.removeFromSuperview();
                view.setHidden(true);
            }
        }
    }
    let Some(view) = backend.widgets.get(&table).cloned() else {
        return;
    };
    let Some(scroll) = view.downcast_ref::<UIScrollView>() else {
        return;
    };
    layout_table(backend, table, scroll);
}

/// Called before a node is destroyed. A table drops its cell mappings and
/// detaches its native cell widgets; a child in a cell leaves its table.
/// Re-run the table's column/document layout when a parent (for example a
/// splitter) changes this view's frame directly. Called from the backend with a
/// plain `&IosBackend`; there is no `setFrame:` callback re-entry.
pub(super) fn layout_if_table(backend: &IosBackend, id: EltId, view: &UIView) {
    if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
        layout_table(backend, id, scroll);
    }
}

pub(super) fn forget(backend: &mut IosBackend, id: EltId) {
    let removed = TABLES.with(|tables| tables.borrow_mut().remove(&id));
    if let Some(state) = removed {
        for child in state.cells.values() {
            if let Some(view) = backend.widgets.get(child).cloned() {
                view.removeFromSuperview();
            }
        }
        for row_view in &state.row_views {
            row_view.removeFromSuperview();
            super::super::retire_native_object(row_view.clone());
        }
        if let Some(header) = &state.header_view {
            header.removeFromSuperview();
        }
        return;
    }
    // The node being destroyed is a cell child, not a table: drop its mapping
    // so a later refill does not keep pointing at a dead native view, and
    // repaint the cell (its text was hidden while the widget occupied it).
    let mut changed_tables = Vec::new();
    TABLES.with(|tables| {
        for (&table_id, state) in tables.borrow_mut().iter_mut() {
            let before = state.cells.len();
            state.cells.retain(|_, child| *child != id);
            if state.cells.len() != before {
                changed_tables.push(table_id);
            }
        }
    });
    for table_id in changed_tables {
        let Some(view) = backend.widgets.get(&table_id).cloned() else {
            continue;
        };
        if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
            layout_table(backend, table_id, scroll);
        }
    }
}

pub(super) fn clear() {
    TABLES.with(|tables| {
        tables.borrow_mut().clear();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_prefix_is_split_into_its_parts() {
        let markup = grid::parse_cell_markup(
            "\u{1}icon=/tmp/x.png;fg=#2da44e;bg=#aaf7f7f7;bold=1;align=right;progress=123;disabled=1;rowheight=31\u{2}hello",
        );
        assert_eq!(markup.icon.as_deref(), Some("/tmp/x.png"));
        assert_eq!(markup.fg, Some(Color::Custom(0x2d, 0xa4, 0x4e)));
        assert_eq!(markup.bg, Some(Color::Custom(0xf7, 0xf7, 0xf7)));
        assert!(markup.bold);
        assert_eq!(markup.align, Some(NSTextAlignment::Right));
        assert_eq!(markup.progress, Some(123));
        assert!(markup.disabled);
        assert_eq!(markup.rowheight, Some(31));
        assert_eq!(markup.text, "hello");
    }

    #[test]
    fn a_plain_cell_is_all_text() {
        let markup = grid::parse_cell_markup("plain");
        assert_eq!(markup.text, "plain");
        assert!(markup.progress.is_none() && markup.icon.is_none());
    }

    #[test]
    fn a_progress_value_is_clamped() {
        let markup = grid::parse_cell_markup("\u{1}progress=9999\u{2}");
        assert_eq!(markup.progress, Some(1000));
    }

    #[test]
    fn explicit_row_heights_are_kept_unfiltered() {
        let rows = vec![
            vec!["\u{1}rowheight=40\u{2}a".to_string()],
            vec!["\u{1}rowheight=24\u{2}b".to_string()],
            vec!["plain".to_string()],
        ];
        let heights = grid::collect_row_heights(&rows);
        assert_eq!(heights.get(&0), Some(&40));
        assert_eq!(heights.get(&1), Some(&24));
        assert_eq!(heights.get(&2), None);
    }

    #[test]
    fn fixed_columns_wider_than_the_viewport_grow_the_document() {
        let specs = parse_columns(&[
            vec!["A".into(), "1".into(), "200".into()],
            vec!["B".into(), "1".into(), "200".into()],
        ]);
        let (widths, total) = column_widths(&specs, 300);
        assert_eq!(widths, vec![200, 200]);
        assert_eq!(total, 400);
    }

    #[test]
    fn weighted_columns_fill_the_viewport() {
        let specs = parse_columns(&[
            vec!["A".into(), "3".into(), String::new(), "right".into()],
            vec!["B".into(), "1".into()],
        ]);
        let (widths, total) = column_widths(&specs, 400);
        assert_eq!(widths.iter().sum::<i32>(), 400);
        assert_eq!(widths[0], 300);
        assert_eq!(total, 400);
        assert_eq!(specs[0].align, NSTextAlignment::Right);
    }
}
