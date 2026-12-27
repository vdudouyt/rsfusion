//! Font chooser: a small native UIKit modal picker.
//!
//! iOS has no `NSFontPanel`; the chooser is a `UIViewController` inside a
//! navigation controller with Cancel/Done buttons, a scrollable `UITableView`
//! of `UIFont.familyNames`, a point-size field and bold/italic/underline/
//! strikeout switches. The family fallback and point-size validation mirror the
//! AppKit port exactly.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    define_class, msg_send, sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSIndexPath, NSObjectProtocol};
use objc2_ui_kit::{
    NSIndexPathUIKitAdditions, UIBarButtonItem, UIBarButtonSystemItem, UIColor, UIFont,
    UIKeyboardType, UILabel, UINavigationController, UIReturnKeyType, UIScrollViewDelegate,
    UISwitch, UITableView, UITableViewCell, UITableViewCellAccessoryType, UITableViewCellStyle,
    UITableViewDataSource, UITableViewDelegate, UITableViewStyle, UITextBorderStyle, UITextField,
    UITextInputTraits, UIView, UIViewAutoresizing, UIViewController,
};

use super::super::{support, IosBackend};
use crate::types::Font;

const MIN_POINT_SIZE: i32 = 1;
const MAX_POINT_SIZE: i32 = 512;

struct FontPickerIvars {
    families: Vec<String>,
    initial: Font,
    selected_row: Cell<usize>,
    done: Rc<Cell<bool>>,
    result: Rc<RefCell<Option<Font>>>,
    controls: Retained<UIView>,
    size_field: Retained<UITextField>,
    bold: Retained<UISwitch>,
    italic: Retained<UISwitch>,
    underline: Retained<UISwitch>,
    strikeout: Retained<UISwitch>,
    table: Retained<UITableView>,
}

define_class!(
    /// The font picker view controller; also its table data source/delegate and
    /// Done/Cancel action target.
    // SAFETY: UIViewController is main-thread-only, the class has no `Drop`,
    // and UIKit calls every method on the main thread. Controls are held by
    // ivars and the view hierarchy; the action targets are unretained bars that
    // live no longer than the controller.
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[ivars = FontPickerIvars]
    struct FontPickerController;

    impl FontPickerController {
        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| self.layout_controls());
        }

        #[unsafe(method(doneTapped:))]
        fn done_tapped(&self, _sender: &AnyObject) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let ivars = self.ivars();
                let selected = ivars.selected_row.get();
                let chosen_family = ivars
                    .families
                    .get(selected)
                    .filter(|family| !family.is_empty())
                    .cloned()
                    .unwrap_or_else(|| ivars.initial.family.clone());
                let point_size = ivars
                    .size_field
                    .text()
                    .map(|value| value.to_string())
                    .unwrap_or_default()
                    .trim()
                    .parse::<i32>()
                    .ok()
                    .filter(|value| (MIN_POINT_SIZE..=MAX_POINT_SIZE).contains(value))
                    .unwrap_or(ivars.initial.point_size);
                let font = Font {
                    family: chosen_family,
                    point_size,
                    bold: ivars.bold.isOn(),
                    italic: ivars.italic.isOn(),
                    underline: ivars.underline.isOn(),
                    strikeout: ivars.strikeout.isOn(),
                };
                *ivars.result.borrow_mut() = Some(font);
            });
            self.ivars().done.set(true);
        }

        #[unsafe(method(cancelTapped:))]
        fn cancel_tapped(&self, _sender: &AnyObject) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                *self.ivars().result.borrow_mut() = None;
            });
            self.ivars().done.set(true);
        }
    }

    unsafe impl UITableViewDataSource for FontPickerController {
        #[unsafe(method(tableView:numberOfRowsInSection:))]
        fn number_of_rows(&self, _table: &UITableView, _section: isize) -> isize {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(|| 0, || self.ivars().families.len() as isize)
        }

        #[allow(deprecated)]
        #[unsafe(method_id(tableView:cellForRowAtIndexPath:))]
        fn cell_for_row(
            &self,
            table: &UITableView,
            index_path: &NSIndexPath,
        ) -> Retained<UITableViewCell> {
            let _retained_self = support::retain_receiver(self);
            let mtm = self.mtm();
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
                let family = usize::try_from(row)
                    .ok()
                    .and_then(|row| self.ivars().families.get(row).cloned())
                    .unwrap_or_default();
                let identifier = support::ns_string("rsfusion-font-family");
                let cell = table
                    .dequeueReusableCellWithIdentifier(&identifier)
                    .unwrap_or_else(|| {
                        UITableViewCell::initWithStyle_reuseIdentifier(
                            mtm.alloc::<UITableViewCell>(),
                            UITableViewCellStyle::Default,
                            Some(&identifier),
                        )
                    });
                if let Some(label) = cell.textLabel() {
                    label.setText(Some(&support::ns_string(&family)));
                }
                let selected = usize::try_from(row)
                    .ok()
                    .is_some_and(|row| row == self.ivars().selected_row.get());
                cell.setAccessoryType(if selected {
                    UITableViewCellAccessoryType::Checkmark
                } else {
                    UITableViewCellAccessoryType::None
                });
                    cell
                },
            )
        }
    }

    unsafe impl UITableViewDelegate for FontPickerController {
        #[unsafe(method(tableView:didSelectRowAtIndexPath:))]
        fn did_select_row(&self, table: &UITableView, index_path: &NSIndexPath) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let row = index_path.row();
                if row >= 0 && (row as usize) < self.ivars().families.len() {
                    self.ivars().selected_row.set(row as usize);
                    table.reloadData();
                }
                table.deselectRowAtIndexPath_animated(index_path, false);
            });
        }
    }

    unsafe impl NSObjectProtocol for FontPickerController {}
    unsafe impl UIScrollViewDelegate for FontPickerController {}
);

impl FontPickerController {
    fn new(
        mtm: MainThreadMarker,
        initial: Font,
        done: Rc<Cell<bool>>,
        result: Rc<RefCell<Option<Font>>>,
    ) -> Retained<Self> {
        let families: Vec<String> = UIFont::familyNames()
            .to_vec()
            .into_iter()
            .map(|family| family.to_string())
            .collect();
        let selected_row = family_index(&families, &initial.family).unwrap_or(0);

        let controls = UIView::initWithFrame(
            mtm.alloc::<UIView>(),
            CGRect::new(CGPoint::ZERO, CGSize::new(320.0, 124.0)),
        );
        controls.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth);

        let size_label = label(
            mtm,
            "Size:",
            CGRect::new(CGPoint::new(0.0, 4.0), CGSize::new(44.0, 30.0)),
        );
        let size_field = UITextField::initWithFrame(
            mtm.alloc::<UITextField>(),
            CGRect::new(CGPoint::new(48.0, 2.0), CGSize::new(80.0, 34.0)),
        );
        size_field.setBorderStyle(UITextBorderStyle::RoundedRect);
        size_field.setText(Some(&support::ns_string(&initial.point_size.to_string())));
        UITextInputTraits::setKeyboardType(&*size_field, UIKeyboardType::NumberPad);
        UITextInputTraits::setReturnKeyType(&*size_field, UIReturnKeyType::Done);
        size_field.setTextAlignment(objc2_ui_kit::NSTextAlignment::Center);

        let bold_label = label(
            mtm,
            "Bold",
            CGRect::new(CGPoint::new(0.0, 46.0), CGSize::new(70.0, 30.0)),
        );
        let bold = switch(
            mtm,
            initial.bold,
            CGRect::new(CGPoint::new(72.0, 44.0), CGSize::new(51.0, 31.0)),
        );
        let italic_label = label(
            mtm,
            "Italic",
            CGRect::new(CGPoint::new(140.0, 46.0), CGSize::new(60.0, 30.0)),
        );
        let italic = switch(
            mtm,
            initial.italic,
            CGRect::new(CGPoint::new(202.0, 44.0), CGSize::new(51.0, 31.0)),
        );
        let underline_label = label(
            mtm,
            "Underline",
            CGRect::new(CGPoint::new(0.0, 86.0), CGSize::new(80.0, 30.0)),
        );
        let underline = switch(
            mtm,
            initial.underline,
            CGRect::new(CGPoint::new(82.0, 84.0), CGSize::new(51.0, 31.0)),
        );
        let strikeout_label = label(
            mtm,
            "Strikeout",
            CGRect::new(CGPoint::new(140.0, 86.0), CGSize::new(80.0, 30.0)),
        );
        let strikeout = switch(
            mtm,
            initial.strikeout,
            CGRect::new(CGPoint::new(222.0, 84.0), CGSize::new(51.0, 31.0)),
        );

        // SAFETY: every element below is a UILabel, UITextField or UISwitch,
        // all of which are UIView subclasses; the cast only widens the type.
        let subviews: [&UIView; 10] = unsafe {
            [
                view_of(&*size_label),
                view_of(&*size_field),
                view_of(&*bold_label),
                view_of(&*bold),
                view_of(&*italic_label),
                view_of(&*italic),
                view_of(&*underline_label),
                view_of(&*underline),
                view_of(&*strikeout_label),
                view_of(&*strikeout),
            ]
        };
        for subview in subviews {
            controls.addSubview(subview);
        }

        let table = UITableView::initWithFrame_style(
            mtm.alloc::<UITableView>(),
            CGRect::ZERO,
            UITableViewStyle::Plain,
        );
        table.setRowHeight(38.0);
        table.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        table.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );

        let this = mtm.alloc::<Self>().set_ivars(FontPickerIvars {
            families,
            initial,
            selected_row: Cell::new(selected_row),
            done,
            result,
            controls: controls.clone(),
            size_field,
            bold,
            italic,
            underline,
            strikeout,
            table: table.clone(),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let root = this.view().expect("UIViewController creates a view");
        root.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        root.addSubview(&controls);
        root.addSubview(&table);
        table.setDataSource(Some(ProtocolObject::from_ref(&*this)));
        // SAFETY: `this` is retained by the caller and implements
        // UITableViewDelegate on the main thread; the delegate property is weak.
        unsafe {
            table.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        }
        this.layout_controls();
        this
    }

    fn layout_controls(&self) {
        let Some(root) = self.viewIfLoaded() else {
            return;
        };
        let bounds = root.bounds();
        let insets = root.safeAreaInsets();
        let margin = 16.0;
        let width = (bounds.size.width - margin * 2.0).max(0.0);
        self.ivars().controls.setFrame(CGRect::new(
            CGPoint::new(margin, insets.top + 8.0),
            CGSize::new(width, 124.0),
        ));
        let table_y = insets.top + 8.0 + 124.0 + 8.0;
        let table_height = (bounds.size.height - insets.bottom - table_y).max(0.0);
        self.ivars().table.setFrame(CGRect::new(
            CGPoint::new(margin, table_y),
            CGSize::new(width, table_height),
        ));
    }
}

/// Reinterpret a UIKit view subclass as `UIView` for `addSubview:`.
///
/// # Safety
///
/// `T` must be a subclass of `UIView`. Every caller in this module passes a
/// `UILabel`, `UITextField` or `UISwitch`, all of which inherit `UIView`.
unsafe fn view_of<T>(object: &T) -> &UIView {
    unsafe { &*(object as *const T as *const UIView) }
}

fn label(mtm: MainThreadMarker, text: &str, frame: CGRect) -> Retained<UILabel> {
    let label = UILabel::new(mtm);
    label.setText(Some(&support::ns_string(text)));
    label.setFrame(frame);
    label
}

fn switch(mtm: MainThreadMarker, on: bool, frame: CGRect) -> Retained<UISwitch> {
    let switch = UISwitch::new(mtm);
    switch.setOn(on);
    switch.setFrame(frame);
    switch
}

pub(super) fn pick(backend: &mut IosBackend, initial: Font) -> Option<Font> {
    let presenter = backend.top_presenter()?;
    let mtm = backend.mtm();
    let done = Rc::new(Cell::new(false));
    let result = Rc::new(RefCell::new(None));
    let controller = FontPickerController::new(mtm, initial, Rc::clone(&done), Rc::clone(&result));
    controller
        .as_super()
        .setTitle(Some(&support::ns_string("Select Font")));
    controller
        .as_super()
        .setPreferredContentSize(CGSize::new(360.0, 480.0));

    // SAFETY: controller is the root of the navigation controller, which
    // retains it for the entire modal loop; bar-item targets are unretained.
    let target: &AnyObject = unsafe { support::as_object(&*controller) };
    let cancel = unsafe {
        UIBarButtonItem::initWithBarButtonSystemItem_target_action(
            mtm.alloc::<UIBarButtonItem>(),
            UIBarButtonSystemItem::Cancel,
            Some(target),
            Some(sel!(cancelTapped:)),
        )
    };
    let done_item = unsafe {
        UIBarButtonItem::initWithBarButtonSystemItem_target_action(
            mtm.alloc::<UIBarButtonItem>(),
            UIBarButtonSystemItem::Done,
            Some(target),
            Some(sel!(doneTapped:)),
        )
    };
    controller
        .as_super()
        .navigationItem()
        .setLeftBarButtonItem(Some(&cancel));
    controller
        .as_super()
        .navigationItem()
        .setRightBarButtonItem(Some(&done_item));

    let nav =
        UINavigationController::initWithRootViewController(mtm.alloc(), controller.as_super());
    nav.setModalPresentationStyle(objc2_ui_kit::UIModalPresentationStyle::FormSheet);
    nav.setModalInPresentation(true);
    super::common::present_and_wait(&presenter, nav.as_super(), Rc::clone(&done));

    super::common::dismiss_controller(nav.as_super(), &presenter);
    let chosen = result.borrow_mut().take();
    chosen
}

fn family_index(families: &[String], wanted: &str) -> Option<usize> {
    families
        .iter()
        .position(|family| family == wanted)
        .or_else(|| families.iter().position(|family| family == "Helvetica"))
        .or_else(|| (!families.is_empty()).then_some(0))
}
