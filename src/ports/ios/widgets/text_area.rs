//! `<TextArea>` — a scrollable, multi-line `UITextView`.
//!
//! User edits are reported by `textViewDidChange:`; the backend's
//! `suppress_echo` filter hides the notification a programmatic `setText:`
//! would otherwise produce. Like the AppKit port, only `Text` has special
//! handling here; colors and enabled/visibility use the shared messages.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{
    UIColor, UIEdgeInsets, UIFont, UILabel, UITextAutocapitalizationType, UITextAutocorrectionType,
    UITextInputTraits, UITextSmartDashesType, UITextSmartInsertDeleteType, UITextSmartQuotesType,
    UITextSpellCheckingType, UITextView, UIView, UIViewAutoresizing,
};

thread_local! {
    /// Placeholder overlays for `<TextArea>` and `<RichTextArea>`, keyed by
    /// node. Removed on widget destroy and cleared on backend shutdown.
    static PLACEHOLDERS: RefCell<HashMap<EltId, Retained<UILabel>>> =
        RefCell::new(HashMap::new());
}

pub(super) fn forget_placeholder(id: EltId) {
    PLACEHOLDERS.with(|placeholders| {
        placeholders.borrow_mut().remove(&id);
    });
}

pub(super) fn clear_placeholders() {
    PLACEHOLDERS.with(|placeholders| placeholders.borrow_mut().clear());
}

pub(super) fn install_placeholder(mtm: objc2::MainThreadMarker, id: EltId, text_view: &UITextView) {
    forget_placeholder(id);
    let label = UILabel::new(mtm);
    // SAFETY: main-thread UIKit calls; UILabel has no internal locking.
    unsafe {
        label.setTextColor(Some(&UIColor::placeholderTextColor()));
        label.setFont(Some(&UIFont::systemFontOfSize(17.0)));
    }
    label.setNumberOfLines(0);
    label.setUserInteractionEnabled(false);
    label.setHidden(true);
    label.setAutoresizingMask(
        UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
    );
    label.setFrame(CGRect::new(CGPoint::new(5.0, 4.0), CGSize::ZERO));
    text_view.addSubview(&label);
    PLACEHOLDERS.with(|placeholders| {
        placeholders.borrow_mut().insert(id, label);
    });
}

pub(super) fn layout_placeholder_public(id: EltId, text_view: &UITextView) {
    layout_placeholder(id, text_view);
}

fn layout_placeholder(id: EltId, text_view: &UITextView) {
    let bounds = text_view.bounds();
    let frame = CGRect::new(
        CGPoint::new(5.0, 4.0),
        CGSize::new(
            (bounds.size.width - 10.0).max(0.0),
            (bounds.size.height - 8.0).max(0.0),
        ),
    );
    PLACEHOLDERS.with(|placeholders| {
        if let Some(label) = placeholders.borrow().get(&id) {
            label.setFrame(frame);
        }
    });
}

pub(super) fn set_placeholder(id: EltId, _text_view: &UITextView, text: &str) {
    PLACEHOLDERS.with(|placeholders| {
        if let Some(label) = placeholders.borrow().get(&id) {
            label.setText(Some(&support::ns_string(text)));
        }
    });
    sync_placeholder(id);
}

pub(super) fn sync_placeholder(id: EltId) {
    PLACEHOLDERS.with(|placeholders| {
        if let Some(label) = placeholders.borrow().get(&id) {
            let has_text = label.text().map(|text| !text.is_empty()).unwrap_or(false);
            let view_empty = label
                .superview()
                .and_then(|view| {
                    view.downcast_ref::<UITextView>()
                        .map(|tv| tv.text().is_empty())
                })
                .unwrap_or(true);
            label.setHidden(!has_text || !view_empty);
        }
    });
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let text = UITextView::initWithFrame(
        mtm.alloc::<UITextView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    text.setEditable(true);
    text.setSelectable(true);
    text.setScrollEnabled(true);
    text.setText(Some(&support::ns_string("")));
    text.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
    text.setFont(Some(&UIFont::systemFontOfSize(17.0)));
    UITextInputTraits::setAutocorrectionType(&*text, UITextAutocorrectionType::No);
    UITextInputTraits::setAutocapitalizationType(&*text, UITextAutocapitalizationType::None);
    UITextInputTraits::setSpellCheckingType(&*text, UITextSpellCheckingType::No);
    UITextInputTraits::setSmartQuotesType(&*text, UITextSmartQuotesType::No);
    UITextInputTraits::setSmartDashesType(&*text, UITextSmartDashesType::No);
    UITextInputTraits::setSmartInsertDeleteType(&*text, UITextSmartInsertDeleteType::No);
    text.setTextContainerInset(UIEdgeInsets {
        top: 4.0,
        left: 4.0,
        bottom: 4.0,
        right: 4.0,
    });
    install_placeholder(mtm, id, &text);

    let delegate = targets::TextAreaDelegate::new(mtm, backend as *mut IosBackend);
    // SAFETY: `delegate` is retained by the backend for the widget's lifetime
    // and implements `UITextViewDelegate` on the main thread.
    unsafe {
        text.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    }
    backend.retain_target(id, delegate);

    parent.addSubview(&text);
    Retained::into_super(Retained::into_super(text))
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(text_view) = view.downcast_ref::<UITextView>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            layout_placeholder(id, text_view);
            true
        }
        (PropKind::Placeholder, PropValue::Text(text)) => {
            set_placeholder(id, text_view, text);
            true
        }
        (PropKind::Text, PropValue::Text(text)) => {
            let current = text_view.text().to_string();
            let unchanged = backend.texts.get(&id) == Some(text);
            backend.texts.insert(id, text.clone());
            // Writing the same string back would move the caret to the end.
            if unchanged || current == *text {
                sync_placeholder(id);
                return true;
            }
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            text_view.setText(Some(&support::ns_string(text)));
            backend.suppress_echo = previous;
            sync_placeholder(id);
            true
        }
        _ => false,
    }
}

/// The size a text area asks for, matching the AppKit port instead of falling
/// back to the generic single-line table.
pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    _view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (240, 100),
        QueryKind::MinSizeHint => (120, 48),
    })
}
