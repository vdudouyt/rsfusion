//! `<GroupBox>` — a decorative rounded `UIView` with a subtle system fill and
//! separator border, plus an optional title label.
//!
//! Like the AppKit port, the box is decoration only: the tree's children remain
//! flat siblings of the group box laid out over it, so the group box's own
//! content view is never used for layout.

use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{NSTextAlignment, UIColor, UIFont, UILabel, UIView};

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let container = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    container.setBackgroundColor(Some(&UIColor::secondarySystemFillColor()));
    container.setClipsToBounds(true);
    let layer = container.layer();
    layer.setCornerRadius(6.0);
    layer.setBorderWidth(1.0);
    let border = UIColor::separatorColor();
    // SAFETY: main-thread UIKit accessor; the returned CGColor is retained for
    // the duration of the setter call.
    let border_color = unsafe { border.CGColor() };
    layer.setBorderColor(Some(&border_color));

    let label = UILabel::new(mtm);
    label.setText(Some(&support::ns_string("")));
    label.setNumberOfLines(0);
    label.setTextAlignment(NSTextAlignment::Left);
    // SAFETY: main-thread UIKit font/color setters; UILabel has no locking.
    unsafe {
        label.setFont(Some(&UIFont::boldSystemFontOfSize(13.0)));
        label.setTextColor(Some(&UIColor::secondaryLabelColor()));
    }
    label.setHidden(true);
    label.setFrame(CGRect::new(CGPoint::new(8.0, 4.0), CGSize::ZERO));
    container.addSubview(&label);

    parent.addSubview(&container);
    container
}

fn label_of(view: &UIView) -> Option<Retained<UILabel>> {
    let subviews = view.subviews();
    for index in 0..subviews.count() {
        if let Ok(found) = subviews.objectAtIndex(index).downcast::<UILabel>() {
            return Some(found);
        }
    }
    None
}

fn layout(view: &UIView) {
    let Some(label) = label_of(view) else {
        return;
    };
    let bounds = view.bounds();
    let width = (bounds.size.width - 16.0).max(0.0);
    let size = label.sizeThatFits(CGSize::new(width, 10_000.0));
    let height = size.height.min(bounds.size.height).max(0.0);
    label.setFrame(CGRect::new(
        CGPoint::new(8.0, 4.0),
        CGSize::new(width, height),
    ));
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    _id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            layout(view);
            true
        }
        (PropKind::Title, PropValue::Text(title)) | (PropKind::Text, PropValue::Text(title)) => {
            if let Some(label) = label_of(view) {
                label.setText(Some(&support::ns_string(title)));
                label.setHidden(title.is_empty());
            }
            layout(view);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let ui_color = if *color == crate::types::Color::Inherit {
                None
            } else {
                Some(support::ui_color(*color))
            };
            if let Some(label) = label_of(view) {
                // SAFETY: main-thread UIKit call; UILabel has no locking.
                unsafe { label.setTextColor(ui_color.as_deref()) };
            }
            true
        }
        _ => false,
    }
}
