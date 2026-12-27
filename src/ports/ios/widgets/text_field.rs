//! `<TextField>` — an editable `UITextField`.
//!
//! Edits are reported through the `EditingChanged` control event; the backend
//! filters echoes of its own programmatic writes (see `suppress_echo`). Secure
//! entry is the native `secureTextEntry` switch, and a leading icon is put in
//! the field's built-in `leftView`.

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind, SelRange};
use objc2::rc::Retained;
use objc2::sel;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSData;
use objc2_ui_kit::{
    UIControlEvents, UIImage, UIImageView, UITextAutocapitalizationType, UITextAutocorrectionType,
    UITextBorderStyle, UITextField, UITextFieldViewMode, UITextInput, UITextInputTraits,
    UITextSmartDashesType, UITextSmartInsertDeleteType, UITextSmartQuotesType,
    UITextSpellCheckingType, UIView, UIViewContentMode,
};

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let field = UITextField::initWithFrame(
        mtm.alloc::<UITextField>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    field.setBorderStyle(UITextBorderStyle::RoundedRect);
    field.setText(Some(&support::ns_string("")));
    // Plain editor behaviour: no autocorrect, smart punctuation, capitalization
    // or spell checking that would silently rewrite the model string.
    UITextInputTraits::setAutocorrectionType(&*field, UITextAutocorrectionType::No);
    UITextInputTraits::setAutocapitalizationType(&*field, UITextAutocapitalizationType::None);
    UITextInputTraits::setSpellCheckingType(&*field, UITextSpellCheckingType::No);
    UITextInputTraits::setSmartQuotesType(&*field, UITextSmartQuotesType::No);
    UITextInputTraits::setSmartDashesType(&*field, UITextSmartDashesType::No);
    UITextInputTraits::setSmartInsertDeleteType(&*field, UITextSmartInsertDeleteType::No);

    let target = targets::TextChangedTarget::new(mtm, backend as *mut IosBackend);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements `textChanged:` on the main thread.
    unsafe {
        field.addTarget_action_forControlEvents(
            Some(&target),
            sel!(textChanged:),
            UIControlEvents::EditingChanged,
        );
        field.addTarget_action_forControlEvents(
            Some(&target),
            sel!(editingDidBegin:),
            UIControlEvents::EditingDidBegin,
        );
        field.addTarget_action_forControlEvents(
            Some(&target),
            sel!(editingDidEnd:),
            UIControlEvents::EditingDidEnd | UIControlEvents::EditingDidEndOnExit,
        );
    }
    backend.retain_target(id, target);

    parent.addSubview(&field);
    Retained::into_super(Retained::into_super(field))
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(field) = view.downcast_ref::<UITextField>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::centered_frame(view, *rect));
            true
        }
        (PropKind::Text, PropValue::Text(text)) => {
            set_text(backend, id, field, text);
            true
        }
        (PropKind::Placeholder, PropValue::Text(text)) => {
            field.setPlaceholder(Some(&support::ns_string(text)));
            true
        }
        (PropKind::Password, PropValue::Bool(secure)) => {
            UITextInputTraits::setSecureTextEntry(field, *secure);
            true
        }
        (PropKind::LeadingIcon, PropValue::Text(name)) => {
            set_leading_icon(backend, field, name);
            true
        }
        (PropKind::SelRange, PropValue::SelRange(range)) => {
            backend.sel_ranges.insert(id, *range);
            let text = backend.texts.get(&id).cloned().unwrap_or_else(|| {
                field
                    .text()
                    .map(|value| value.to_string())
                    .unwrap_or_default()
            });
            apply_sel_range(field, *range, &text);
            true
        }
        _ => false,
    }
}

fn set_text(backend: &mut IosBackend, id: EltId, field: &UITextField, text: &str) {
    let current = field
        .text()
        .map(|value| value.to_string())
        .unwrap_or_default();
    backend.texts.insert(id, text.to_string());
    if current == text {
        return;
    }
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    field.setText(Some(&support::ns_string(text)));
    backend.suppress_echo = previous;
    if let Some(&range) = backend.sel_ranges.get(&id) {
        apply_sel_range(field, range, text);
    }
}

/// Re-assert the model's selection once the field actually becomes first
/// responder, when UIKit is willing to keep it.
pub(super) fn reapply_selection(backend: &IosBackend, id: EltId, field: &UITextField) {
    let Some(&range) = backend.sel_ranges.get(&id) else {
        return;
    };
    let text = backend.texts.get(&id).cloned().unwrap_or_else(|| {
        field
            .text()
            .map(|value| value.to_string())
            .unwrap_or_default()
    });
    apply_sel_range(field, range, &text);
}

/// Show `range` as the field's selection, converting character positions to
/// UTF-16 units (the units `UITextInput` ranges use).
fn apply_sel_range(field: &UITextField, range: SelRange, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    let units = |count: usize| -> usize {
        chars
            .iter()
            .take(count.min(chars.len()))
            .map(|ch| ch.len_utf16())
            .sum()
    };
    let total = units(chars.len());
    let (location, length) = match range {
        SelRange::None => (0, 0),
        SelRange::All => (0, total),
        SelRange::Range(start, end) if end > start => {
            let start = start.min(chars.len());
            let end = end.min(chars.len());
            let from = units(start);
            (from, units(end).saturating_sub(from))
        }
        SelRange::Range(start, _) => {
            let at = units(start.min(chars.len()));
            (at, 0)
        }
    };

    let beginning = field.beginningOfDocument();
    let from_position = field.positionFromPosition_offset(&beginning, location as isize);
    let to_position = field.positionFromPosition_offset(&beginning, (location + length) as isize);
    if let (Some(from), Some(to)) = (from_position, to_position) {
        if let Some(selected) = field.textRangeFromPosition_toPosition(&from, &to) {
            field.setSelectedTextRange(Some(&selected));
        }
    }
}

fn set_leading_icon(backend: &mut IosBackend, field: &UITextField, name: &str) {
    let Some(bytes) = crate::icon::icon_bytes(name) else {
        field.setLeftView(None);
        field.setLeftViewMode(UITextFieldViewMode::Never);
        return;
    };
    let mtm = backend.mtm();
    let data = NSData::with_bytes(bytes);
    let Some(image) = UIImage::initWithData(mtm.alloc::<UIImage>(), &data) else {
        field.setLeftView(None);
        field.setLeftViewMode(UITextFieldViewMode::Never);
        return;
    };
    let (width, height) = support::png_pixels(bytes).unwrap_or_else(|| {
        // SAFETY: main-thread UIKit accessor for an image we just created.
        let size = unsafe { image.size() };
        (
            (size.width.round() as u32).max(1),
            (size.height.round() as u32).max(1),
        )
    });
    let icon_w = (width as f64).min(22.0).max(1.0);
    let icon_h = (height as f64).min(22.0).max(1.0);
    let container = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::new(icon_w + 12.0, icon_h)),
    );
    let image_view = UIImageView::initWithFrame(
        mtm.alloc::<UIImageView>(),
        CGRect::new(CGPoint::new(4.0, 0.0), CGSize::new(icon_w, icon_h)),
    );
    image_view.setImage(Some(&image));
    image_view.setContentMode(UIViewContentMode::ScaleAspectFit);
    container.addSubview(&image_view);
    field.setLeftView(Some(&container));
    field.setLeftViewMode(UITextFieldViewMode::Always);
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let field = view.downcast_ref::<UITextField>()?;
    let size = field.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    // An editable field often reports no useful width of its own; mirror the
    // AppKit/Qt hints: a fixed 150 for the size hint and a narrower floor for
    // squeezing layouts.
    let width = match what {
        QueryKind::SizeHint => {
            let natural = if size.width.is_finite() && size.width > 0.0 {
                size.width
            } else {
                0.0
            };
            natural.max(150.0)
        }
        QueryKind::MinSizeHint => 50.0,
    };
    let height = if size.height.is_finite() && size.height > 0.0 {
        size.height
    } else {
        22.0
    };
    Some((width.round() as i32, height.round() as i32))
}
