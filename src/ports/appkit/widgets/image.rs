//! `<Image>` — an `NSImageView`.
//!
//! The `Text` prop carries an icon name, not a string to show: it is looked up
//! in the view's embedded icon table. A name without bytes falls back to a
//! label, which is what Qt's `QLabel`-based image does with arbitrary text.
//!
//! The embedded PNGs are 1x, so the image's point size is set to the PNG's
//! pixel size; otherwise AppKit's generic measurement would take the 72-dpi
//! default. `IconSize` overrides both axes with one square edge.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSAutoresizingMaskOptions, NSImage, NSImageView, NSTextField, NSView};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString};

thread_local! {
    /// The square edge `IconSize` asked for, per node. An arena slot can be
    /// reused after a widget is destroyed, so `create` resets the entry.
    static ICON_SIZES: RefCell<HashMap<EltId, i32>> = RefCell::new(HashMap::new());
}

fn icon_size(id: EltId) -> i32 {
    ICON_SIZES.with(|sizes| sizes.borrow().get(&id).copied().unwrap_or(0))
}

fn set_icon_size(id: EltId, size: i32) {
    ICON_SIZES.with(|sizes| {
        sizes.borrow_mut().insert(id, size.max(0));
    });
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    set_icon_size(id, 0);

    let mtm = backend.mtm();
    let image = NSImageView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );

    // The fallback label is created up front and hidden whenever an icon is
    // found. It follows the image view's frame through the autoresizing mask,
    // so no per-layout bookkeeping is needed.
    let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    label.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    label.setFrame(image.bounds());
    image.addSubview(&label);

    parent.addSubview(&image);
    Retained::into_super(Retained::into_super(image))
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(image_view) = view.downcast_ref::<NSImageView>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Text, PropValue::Text(source)) => {
            show_source(image_view, id, source);
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            set_icon_size(id, size);
            if let Some(image) = image_view.image() {
                if size > 0 {
                    image.setSize(NSSize::new(size as f64, size as f64));
                }
            }
            true
        }
        _ => false,
    }
}

/// Show the icon named `source`, or its text when the name has no embedded
/// bytes. The label is the image view's only subview.
fn show_source(image_view: &NSImageView, id: EltId, source: &str) {
    if let Some(bytes) = crate::icon::icon_bytes(source) {
        let data = NSData::with_bytes(bytes);
        if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
            let (width, height) = png_pixels(bytes).unwrap_or_else(|| {
                let size = image.size();
                (size.width as u32, size.height as u32)
            });
            let size = icon_size(id);
            if size > 0 {
                image.setSize(NSSize::new(size as f64, size as f64));
            } else {
                // The PNGs are 1x, so their pixels are their natural points.
                image.setSize(NSSize::new(width as f64, height as f64));
            }
            image_view.setImage(Some(&image));
            if let Some(label) = fallback_label(image_view) {
                label.setHidden(true);
            }
            return;
        }
    }

    image_view.setImage(None);
    if let Some(label) = fallback_label(image_view) {
        label.setStringValue(&support::ns_string(source));
        label.setHidden(false);
    }
}

fn fallback_label(image_view: &NSImageView) -> Option<Retained<NSTextField>> {
    let subviews = image_view.subviews();
    if subviews.count() == 0 {
        return None;
    }
    subviews.objectAtIndex(0).downcast::<NSTextField>().ok()
}

/// The pixel dimensions in a PNG's IHDR chunk. The icon table embeds PNGs, and
/// `NSImage` alone does not expose the pixel buffer for a 1x image.
fn png_pixels(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}
