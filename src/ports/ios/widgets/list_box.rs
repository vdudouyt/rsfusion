//! `<ListBox>` — a single-column `UITableView` backed by `Options`.
//!
//! The list items live in a per-node side table because `UITableView` asks its
//! data source for cells by index. A row tap reports
//! [`Event::SelectionChanged`] with the selected row, matching the AppKit
//! port's single-selection `NSTableView`. Programmatic `Options` and
//! `Selection` updates run inside the backend's echo guard.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSIndexPath, NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    NSIndexPathUIKitAdditions, UIColor, UIScrollViewDelegate, UITableView, UITableViewCell,
    UITableViewCellSeparatorStyle, UITableViewCellStyle, UITableViewDataSource,
    UITableViewDelegate, UITableViewScrollPosition, UITableViewStyle, UIView,
};

struct ListBoxState {
    rows: Vec<String>,
    fg: Option<Color>,
}

impl Default for ListBoxState {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            fg: None,
        }
    }
}

thread_local! {
    /// Rows and explicit foreground colour for each live list box.
    static LIST_BOXES: RefCell<HashMap<EltId, ListBoxState>> = RefCell::new(HashMap::new());
}

pub(super) fn forget(id: EltId) {
    LIST_BOXES.with(|boxes| {
        boxes.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    LIST_BOXES.with(|boxes| boxes.borrow_mut().clear());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut ListBoxState) -> R) -> R {
    LIST_BOXES.with(|boxes| f(boxes.borrow_mut().entry(id).or_default()))
}

struct ListBoxTargetIvars {
    context: CallbackContext,
    id: EltId,
    mtm: MainThreadMarker,
}

define_class!(
    /// Supplies the rows of one list and reports a user selection through the
    /// backend.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives the data source and delegate on the main
    // thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ListBoxTargetIvars]
    struct ListBoxTarget;

    unsafe impl UITableViewDataSource for ListBoxTarget {
        #[unsafe(method(tableView:numberOfRowsInSection:))]
        fn number_of_rows(&self, _table: &UITableView, _section: isize) -> isize {
            let _retained_self = support::retain_receiver(self);
            let id = self.ivars().id;
            support::guard_callback_value(
                || 0,
                || with_state(id, |state| state.rows.len() as isize),
            )
        }

        #[allow(deprecated)]
        #[unsafe(method_id(tableView:cellForRowAtIndexPath:))]
        fn cell_for_row(
            &self,
            table: &UITableView,
            index_path: &NSIndexPath,
        ) -> Retained<UITableViewCell> {
            let _retained_self = support::retain_receiver(self);
            let id = self.ivars().id;
            let mtm = self.ivars().mtm;
            support::guard_callback_value(
                || {
                    UITableViewCell::initWithStyle_reuseIdentifier(
                        mtm.alloc::<UITableViewCell>(),
                        UITableViewCellStyle::Default,
                        None,
                    )
                },
                || {
                    let row = index_path.row();
                    let text = usize::try_from(row)
                        .ok()
                        .and_then(|row| with_state(id, |state| state.rows.get(row).cloned()))
                        .unwrap_or_default();
                    let fg = with_state(id, |state| state.fg);
                    let identifier = support::ns_string("rsfusion-list-cell");
                    let cell = table
                        .dequeueReusableCellWithIdentifier(&identifier)
                        .unwrap_or_else(|| {
                            UITableViewCell::initWithStyle_reuseIdentifier(
                                mtm.alloc::<UITableViewCell>(),
                                UITableViewCellStyle::Default,
                                Some(&identifier),
                            )
                        });
                    cell.setBackgroundColor(None);
                    let selected = UIView::initWithFrame(
                        mtm.alloc::<UIView>(),
                        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
                    );
                    selected.setBackgroundColor(Some(&UIColor::secondarySystemFillColor()));
                    cell.setSelectedBackgroundView(Some(&selected));
                    if let Some(label) = cell.textLabel() {
                        label.setText(Some(&support::ns_string(&text)));
                        let color = fg
                            .map(support::ui_color)
                            .unwrap_or_else(UIColor::labelColor);
                        // SAFETY: main-thread UIKit call; UILabel has no locking.
                        unsafe { label.setTextColor(Some(&color)) };
                    }
                    cell
                },
            )
        }
    }

    unsafe impl UITableViewDelegate for ListBoxTarget {
        #[unsafe(method(tableView:didSelectRowAtIndexPath:))]
        fn did_select_row(&self, _table: &UITableView, index_path: &NSIndexPath) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                let row = index_path.row();
                if row < 0 {
                    return;
                }
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_target_event(object, Event::SelectionChanged(vec![row as usize]));
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for ListBoxTarget {}
    unsafe impl UIScrollViewDelegate for ListBoxTarget {}
);

impl ListBoxTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ListBoxTargetIvars {
            context: CallbackContext::new(backend),
            id,
            mtm,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

targets::impl_backend_callback!(ListBoxTarget);

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let table = UITableView::initWithFrame_style(
        mtm.alloc::<UITableView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
        UITableViewStyle::Plain,
    );
    table.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    table.setSeparatorStyle(UITableViewCellSeparatorStyle::SingleLine);
    table.setAllowsMultipleSelection(false);
    table.setAllowsSelection(true);
    table.setContentInsetAdjustmentBehavior(
        objc2_ui_kit::UIScrollViewContentInsetAdjustmentBehavior::Never,
    );
    let footer = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    table.setTableFooterView(Some(&footer));

    let target = ListBoxTarget::new(mtm, backend as *mut IosBackend, id);
    table.setDataSource(Some(ProtocolObject::from_ref(&*target)));
    // SAFETY: `target` is retained by the backend for the widget's lifetime;
    // the delegate property is weak.
    unsafe {
        table.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    }
    backend.retain_target(id, target);
    with_state(id, |_| {});

    parent.addSubview(&table);
    Retained::into_super(Retained::into_super(table))
}

#[allow(deprecated)]
fn update_visible_text_colors(table: &UITableView, fg: Option<Color>) {
    let cells = table.visibleCells();
    for index in 0..cells.count() {
        let cell = cells.objectAtIndex(index);
        if let Some(label) = cell.textLabel() {
            let color = fg
                .map(support::ui_color)
                .unwrap_or_else(UIColor::labelColor);
            // SAFETY: main-thread UIKit call; UILabel has no locking.
            unsafe { label.setTextColor(Some(&color)) };
        }
    }
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(table) = view.downcast_ref::<UITableView>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Options, PropValue::Options(options)) => {
            with_state(id, |state| state.rows = options.clone());
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            table.reloadData();
            backend.suppress_echo = previous;
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            if let Some(selected) = table.indexPathsForSelectedRows() {
                for index in 0..selected.count() {
                    let path = selected.objectAtIndex(index);
                    table.deselectRowAtIndexPath_animated(&path, false);
                }
            }
            let count = with_state(id, |state| state.rows.len());
            if let Some(&row) = rows.first() {
                if row < count {
                    let path = NSIndexPath::indexPathForRow_inSection(row as isize, 0);
                    table.selectRowAtIndexPath_animated_scrollPosition(
                        Some(&path),
                        false,
                        UITableViewScrollPosition::None,
                    );
                }
            }
            backend.suppress_echo = previous;
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let stored = (*color != Color::Inherit).then_some(*color);
            with_state(id, |state| state.fg = stored);
            update_visible_text_colors(table, stored);
            true
        }
        (PropKind::Enabled, PropValue::Bool(enabled)) => {
            table.setUserInteractionEnabled(*enabled);
            table.setScrollEnabled(*enabled);
            table.setAllowsSelection(*enabled);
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
