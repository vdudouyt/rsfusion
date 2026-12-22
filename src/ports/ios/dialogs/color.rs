//! Colour chooser backed by `UIColorPickerViewController` (iOS 14+).
//!
//! The picker is presented inside a small modal navigation controller with
//! explicit Cancel/Done buttons so the synchronous `Option<Color>` contract is
//! unambiguous. Its delegate also handles `didSelectColor:continuously:` and
//! `didFinish:`; the selected sRGB components are always returned as
//! `Color::Custom`, matching the iOS port's requirement.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{
    define_class, msg_send, sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    UIBarButtonItem, UIBarButtonSystemItem, UIColor, UIColorPickerViewController,
    UIColorPickerViewControllerDelegate, UINavigationController, UIViewAutoresizing,
    UIViewController,
};

use super::super::{support, IosBackend};
use crate::types::Color;

struct CoordinatorIvars {
    picker: Retained<UIColorPickerViewController>,
    result: Rc<RefCell<Option<Color>>>,
    done: Rc<Cell<bool>>,
    last_color: RefCell<Option<Color>>,
}

define_class!(
    /// Picker delegate and Cancel/Done action target. Kept alive on the stack
    /// for the duration of the nested run loop; both UIKit properties are weak.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit invokes every callback on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = CoordinatorIvars]
    struct ColorPickerCoordinator;

    impl ColorPickerCoordinator {
        #[unsafe(method(cancelTapped:))]
        fn cancel_tapped(&self, _sender: &objc2::runtime::AnyObject) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                *self.ivars().result.borrow_mut() = None;
            });
            self.ivars().done.set(true);
        }

        #[unsafe(method(doneTapped:))]
        fn done_tapped(&self, _sender: &objc2::runtime::AnyObject) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let color = color_from_ui(&self.ivars().picker.selectedColor());
                *self.ivars().result.borrow_mut() = Some(color);
            });
            self.ivars().done.set(true);
        }
    }

    unsafe impl UIColorPickerViewControllerDelegate for ColorPickerCoordinator {
        #[unsafe(method(colorPickerViewController:didSelectColor:continuously:))]
        fn did_select(
            &self,
            _controller: &UIColorPickerViewController,
            color: &UIColor,
            _continuously: bool,
        ) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                *self.ivars().last_color.borrow_mut() = Some(color_from_ui(color));
            });
        }

        #[unsafe(method(colorPickerViewControllerDidFinish:))]
        fn did_finish(&self, controller: &UIColorPickerViewController) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let color = color_from_ui(&controller.selectedColor());
                *self.ivars().result.borrow_mut() = Some(color);
            });
            self.ivars().done.set(true);
        }
    }

    unsafe impl NSObjectProtocol for ColorPickerCoordinator {}
);

impl ColorPickerCoordinator {
    fn new(
        mtm: MainThreadMarker,
        picker: Retained<UIColorPickerViewController>,
        result: Rc<RefCell<Option<Color>>>,
        done: Rc<Cell<bool>>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(CoordinatorIvars {
            picker,
            result,
            done,
            last_color: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn pick(backend: &mut IosBackend, initial: Color) -> Option<Color> {
    let presenter = backend.top_presenter()?;
    let mtm = backend.mtm();
    let picker = UIColorPickerViewController::new(mtm);
    picker.setSelectedColor(&support::ui_color(initial));
    picker.setSupportsAlpha(false);

    let result = Rc::new(RefCell::new(None));
    let done = Rc::new(Cell::new(false));
    let coordinator =
        ColorPickerCoordinator::new(mtm, picker.clone(), Rc::clone(&result), Rc::clone(&done));
    picker.setDelegate(Some(ProtocolObject::from_ref(&*coordinator)));

    let host = UIViewController::new(mtm);
    host.setTitle(Some(&support::ns_string("Select Colour")));
    let host_view = host.view().expect("UIViewController creates a view");
    host_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    host.addChildViewController(&picker.as_super());
    if let Some(picker_view) = picker.as_super().view() {
        picker_view.setFrame(host_view.bounds());
        picker_view.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        host_view.addSubview(&picker_view);
    }
    picker.as_super().didMoveToParentViewController(Some(&host));

    // SAFETY: coordinator is retained for the whole modal loop and implements
    // both selectors on the main thread; bar button targets are unretained.
    let target: &objc2::runtime::AnyObject = unsafe { support::as_object(&*coordinator) };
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
    host.navigationItem().setLeftBarButtonItem(Some(&cancel));
    host.navigationItem()
        .setRightBarButtonItem(Some(&done_item));

    let nav = UINavigationController::initWithRootViewController(mtm.alloc(), &host);
    nav.setModalPresentationStyle(objc2_ui_kit::UIModalPresentationStyle::FormSheet);
    nav.setModalInPresentation(true);
    super::common::present_and_wait(&presenter, nav.as_super(), Rc::clone(&done));

    picker.setDelegate(None);
    super::common::dismiss_controller(nav.as_super(), &presenter);
    let chosen = result.borrow_mut().take();
    chosen
}

/// Convert a UIKit colour to opaque sRGB bytes, always returning `Custom`.
fn color_from_ui(color: &UIColor) -> Color {
    let (mut red, mut green, mut blue, mut alpha) = (0.0, 0.0, 0.0, 0.0);
    let converted =
        unsafe { color.getRed_green_blue_alpha(&mut red, &mut green, &mut blue, &mut alpha) };
    if !converted {
        let (mut white, mut alpha) = (0.0, 0.0);
        let gray = unsafe { color.getWhite_alpha(&mut white, &mut alpha) };
        if gray {
            red = white;
            green = white;
            blue = white;
        }
    }
    let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::Custom(byte(red), byte(green), byte(blue))
}
