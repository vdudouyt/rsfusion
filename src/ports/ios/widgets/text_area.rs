//! `<TextArea>` — a scrollable, multi-line `UITextView`.
//!
//! User edits are reported by `textViewDidChange:`; the backend's
//! `suppress_echo` filter hides the notification a programmatic `setText:`
//! would otherwise produce. Like the AppKit port, only `Text` has special
//! handling here; colors and enabled/visibility use the shared messages.

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{UIColor, UIEdgeInsets, UIFont, UITextView, UIView};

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
    text.setTextContainerInset(UIEdgeInsets {
        top: 4.0,
        left: 4.0,
        bottom: 4.0,
        right: 4.0,
    });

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
        (PropKind::Text, PropValue::Text(text)) => {
            let current = text_view.text().to_string();
            let unchanged = backend.texts.get(&id) == Some(text);
            backend.texts.insert(id, text.clone());
            // Writing the same string back would move the caret to the end.
            if unchanged || current == *text {
                return true;
            }
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            text_view.setText(Some(&support::ns_string(text)));
            backend.suppress_echo = previous;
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
