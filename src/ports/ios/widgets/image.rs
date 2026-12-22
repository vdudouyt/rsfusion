//! `<Image>` — a `UIImageView` loading embedded icon bytes, with a `UILabel`
//! fallback for arbitrary text that has no embedded image.
//!
//! The `Text` prop carries an icon name, looked up in `crate::icon`. Decoded
//! image metadata is cached per node and removed on destroy; `IconSize` sets
//! the square point size by giving `UIImage` the matching scale factor so the
//! bitmap keeps its pixel data but reports the requested point size.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSData;
use objc2_ui_kit::{
    UIColor, UIImage, UIImageView, UILabel, UIView, UIViewAutoresizing, UIViewContentMode,
};

#[derive(Clone)]
struct ImageInfo {
    source: String,
    pixel_size: Option<(u32, u32)>,
    icon_size: i32,
}

thread_local! {
    /// Per-node icon metadata: source, decoded pixel size and requested point
    /// size. Cleaned on widget destroy so reused arena slots start fresh.
    static IMAGES: RefCell<HashMap<EltId, ImageInfo>> = RefCell::new(HashMap::new());
}

pub(super) fn forget(id: EltId) {
    IMAGES.with(|images| {
        images.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    IMAGES.with(|images| images.borrow_mut().clear());
}

fn info(id: EltId) -> Option<ImageInfo> {
    IMAGES.with(|images| images.borrow().get(&id).cloned())
}

fn update_info(id: EltId, mutate: impl FnOnce(&mut ImageInfo)) {
    IMAGES.with(|images| {
        let mut images = images.borrow_mut();
        let entry = images.entry(id).or_insert_with(|| ImageInfo {
            source: String::new(),
            pixel_size: None,
            icon_size: 0,
        });
        mutate(entry);
    });
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let image_view = UIImageView::initWithFrame(
        mtm.alloc::<UIImageView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    image_view.setContentMode(UIViewContentMode::Center);

    let label = UILabel::new(mtm);
    label.setText(Some(&support::ns_string("")));
    label.setNumberOfLines(0);
    // SAFETY: main-thread UIKit call; UILabel has no internal locking.
    unsafe { label.setTextColor(Some(&UIColor::labelColor())) };
    label.setAutoresizingMask(
        UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
    );
    label.setFrame(image_view.bounds());
    image_view.addSubview(&label);

    parent.addSubview(&image_view);
    Retained::into_super(image_view)
}

fn fallback_label_of(image_view: &UIImageView) -> Option<Retained<UILabel>> {
    let subviews = image_view.subviews();
    for index in 0..subviews.count() {
        if let Ok(found) = subviews.objectAtIndex(index).downcast::<UILabel>() {
            return Some(found);
        }
    }
    None
}

fn show_source(mtm: MainThreadMarker, id: EltId, image_view: &UIImageView, source: &str) {
    let icon_size = info(id).map(|info| info.icon_size).unwrap_or(0);
    if let Some(bytes) = crate::icon::icon_bytes(source) {
        let png = support::png_pixels(bytes);
        let scale = if icon_size > 0 {
            match png {
                Some((width, height)) => width.max(height).max(1) as f64 / icon_size.max(1) as f64,
                None => 1.0,
            }
        } else {
            1.0
        };
        let data = NSData::with_bytes(bytes);
        let image = if icon_size > 0 {
            // SAFETY: main-thread UIKit constructor with valid PNG data.
            UIImage::initWithData_scale(mtm.alloc::<UIImage>(), &data, scale)
        } else {
            UIImage::initWithData(mtm.alloc::<UIImage>(), &data)
        };
        if let Some(image) = image {
            let pixel_size = png.unwrap_or_else(|| {
                // SAFETY: main-thread UIKit accessor for an image we just made.
                let size = unsafe { image.size() };
                (
                    (size.width.round() as u32).max(1),
                    (size.height.round() as u32).max(1),
                )
            });
            update_info(id, |info| {
                info.source = source.to_string();
                info.pixel_size = Some(pixel_size);
            });
            image_view.setImage(Some(&image));
            if let Some(label) = fallback_label_of(image_view) {
                label.setHidden(true);
            }
            return;
        }
    }

    update_info(id, |info| {
        info.source = source.to_string();
        info.pixel_size = None;
    });
    image_view.setImage(None);
    if let Some(label) = fallback_label_of(image_view) {
        label.setText(Some(&support::ns_string(source)));
        label.setHidden(source.is_empty());
    }
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(image_view) = view.downcast_ref::<UIImageView>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            layout_fallback_label(view);
            true
        }
        (PropKind::Text, PropValue::Text(source)) => {
            backend.texts.insert(id, source.clone());
            show_source(backend.mtm(), id, image_view, source);
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            update_info(id, |info| info.icon_size = size);
            let source = info(id).map(|info| info.source).unwrap_or_default();
            if !source.is_empty() {
                show_source(backend.mtm(), id, image_view, &source);
            }
            true
        }
        _ => false,
    }
}

/// Keep the fallback text label filling an image view whose frame was set by a
/// parent (such as a table cell) rather than the Geometry prop.
pub(super) fn layout_fallback_label(view: &UIView) {
    if let Some(image_view) = view.downcast_ref::<UIImageView>() {
        if let Some(label) = fallback_label_of(image_view) {
            label.setFrame(view.bounds());
        }
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    id: EltId,
    view: &UIView,
    _what: QueryKind,
) -> Option<(i32, i32)> {
    let image_view = view.downcast_ref::<UIImageView>()?;
    let info = info(id)?;
    if let Some((pixel_width, pixel_height)) = info.pixel_size {
        if info.icon_size > 0 {
            let size = info.icon_size;
            return Some((size, size));
        }
        return Some((pixel_width.max(1) as i32, pixel_height.max(1) as i32));
    }
    if info.source.is_empty() {
        return None;
    }
    let label = fallback_label_of(image_view)?;
    let size = label.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    if size.width <= 0.0 || size.height <= 0.0 {
        return None;
    }
    Some((size.width.ceil() as i32, size.height.ceil() as i32))
}
