//! `<Button>` — a native `NSButton`.
//!
//! `clicked:` is a target/action pair. Both `target` and `action` are weak on
//! `NSControl`, so the backend keeps the `ActionTarget` alive (see
//! [`AppKitBackend::retain_target`]).

use super::super::{targets, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{
    NSButton, NSCellImagePosition, NSControlStateValueOff, NSControlStateValueOn, NSImage, NSView,
};
use objc2_foundation::{NSData, NSSize, NSString};

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(&NSString::from_str(""), None, None, backend.mtm())
    };
    parent.addSubview(&button);

    let target = targets::ActionTarget::new(backend as *mut AppKitBackend);
    unsafe {
        button.setTarget(Some(&target));
        button.setAction(Some(sel!(clicked:)));
    }
    backend.retain_target(id, target);

    Retained::into_super(Retained::into_super(button))
}

/// A button with an image and no title shows only the image; one that also has
/// text keeps the image beside it. Called again after the title changes.
pub(crate) fn sync_image_position(button: &NSButton) {
    if button.image().is_none() {
        return;
    }
    let has_text = !button.title().to_string().is_empty();
    button.setImagePosition(if has_text {
        NSCellImagePosition::ImageLeft
    } else {
        NSCellImagePosition::ImageOnly
    });
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(button) = view.downcast_ref::<NSButton>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::Icon, PropValue::Text(name)) => {
            if let Some(bytes) = crate::icon::icon_bytes(name) {
                let data = NSData::with_bytes(bytes);
                if let Some(image) = NSImage::initWithData(backend.mtm().alloc(), &data) {
                    button.setImage(Some(&image));
                    sync_image_position(button);
                }
            }
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            if let Some(image) = button.image() {
                let size = (*size).max(0) as f64;
                if size > 0.0 {
                    image.setSize(NSSize::new(size, size));
                }
            }
            true
        }
        (PropKind::Flat, PropValue::Bool(flat)) => {
            button.setBordered(!*flat);
            true
        }
        (PropKind::Down, PropValue::Bool(down)) => {
            button.setButtonType(objc2_app_kit::NSButtonType::PushOnPushOff);
            button.setState(if *down {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            true
        }
        _ => false,
    }
}
