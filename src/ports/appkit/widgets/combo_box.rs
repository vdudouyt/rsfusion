//! `<ComboBox>` — a native `NSComboBox`.
//!
//! `Options` refills the popup list and `Text` picks the current item; an
//! `NSComboBoxDelegate` reports a user selection back as
//! [`Event::TextChanged`], matching the Qt5 port's `currentIndexChanged` slot.
//!
//! Both directions suppress the echo around their own programmatic writes:
//! `addItemsWithObjectValues:` selects the first item, and
//! `selectItemWithObjectValue:` notifies the delegate as well, exactly like
//! `QComboBox_insertItem`/`setCurrentIndex` do.

use std::cell::Cell;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSComboBox, NSComboBoxDelegate, NSControlTextEditingDelegate, NSTextFieldDelegate, NSView,
};
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSString};

struct ComboBoxIvars {
    backend: Cell<usize>,
}

impl ComboBoxIvars {
    fn new(backend: *mut AppKitBackend) -> Self {
        Self {
            backend: Cell::new(backend as usize),
        }
    }

    fn with(&self, f: impl FnOnce(&mut AppKitBackend)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) });
    }
}

define_class!(
    /// Reports a user picking an item from the popup.
    // SAFETY: the protocol is main-thread-only, which the class declares; the
    // ivars are an integer, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ComboBoxIvars]
    struct ComboBoxDelegate;

    impl ComboBoxDelegate {
        #[unsafe(method(comboBoxSelectionDidChange:))]
        fn selection_changed(&self, notification: &NSNotification) {
            let Some(object) = notification.object() else {
                return;
            };
            let combo: Retained<NSComboBox> = unsafe { Retained::cast_unchecked(object) };
            // Ask the item list rather than the text field: AppKit posts this
            // notification from inside `selectItemAtIndex:`, before the field
            // has refreshed its string, and the item list is the source of
            // truth in both that case and a real popup selection.
            let index = combo.indexOfSelectedItem();
            let text = if index >= 0 {
                let value = combo.itemObjectValueAtIndex(index);
                let string: Retained<NSString> = unsafe { Retained::cast_unchecked(value) };
                string.to_string()
            } else {
                combo.stringValue().to_string()
            };
            let target = self as *const Self as usize;
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_target_event(target, Event::TextChanged(text));
            });
        }
    }

    unsafe impl NSObjectProtocol for ComboBoxDelegate {}
    unsafe impl NSControlTextEditingDelegate for ComboBoxDelegate {}
    unsafe impl NSTextFieldDelegate for ComboBoxDelegate {}
    unsafe impl NSComboBoxDelegate for ComboBoxDelegate {}
);

impl ComboBoxDelegate {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ComboBoxIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let combo = NSComboBox::new(backend.mtm());
    // `QComboBox` is not editable unless asked to be; NSComboBox is by default.
    combo.setEditable(false);
    parent.addSubview(&combo);

    let delegate = ComboBoxDelegate::new(backend.mtm(), backend as *mut AppKitBackend);
    unsafe { combo.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    backend.retain_target(id, delegate);

    Retained::into_super(Retained::into_super(Retained::into_super(combo)))
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(combo) = view.downcast_ref::<NSComboBox>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(super::super::support::centered_frame(
                view,
                *rect,
                backend.content_height(),
            ));
            true
        }
        (PropKind::Options, PropValue::Options(options)) => {
            let strings: Vec<Retained<NSString>> = options
                .iter()
                .map(|option| support::ns_string(option))
                .collect();
            let array = NSArray::from_retained_slice(&strings);
            // `addItemsWithObjectValues:` takes an untyped array; the objects
            // are all `NSString`s, so the erasure is sound.
            let array: Retained<NSArray> = unsafe { Retained::cast_unchecked(array) };
            backend.suppress_echo = true;
            unsafe {
                combo.removeAllItems();
                combo.addItemsWithObjectValues(&array);
            }
            backend.suppress_echo = false;
            true
        }
        (PropKind::Text, PropValue::Text(text)) => {
            // Selecting the item already shown would only re-notify the
            // delegate; leave the current selection alone.
            if combo.stringValue().to_string() == *text {
                return true;
            }
            let value = support::ns_string(text);
            let object = &*value as *const NSString as *const AnyObject;
            // Qt leaves the selection untouched when the model value is not
            // one of the `<Option>`s; doing the same here also keeps the first
            // item selected while a model is still empty.
            if unsafe { combo.indexOfItemWithObjectValue(&*object) } < 0 {
                return true;
            }
            backend.suppress_echo = true;
            unsafe { combo.selectItemWithObjectValue(Some(&*object)) };
            backend.suppress_echo = false;
            true
        }
        // Geometry, title, enabled, tooltip etc. stay with the shared handler.
        _ => false,
    }
}
