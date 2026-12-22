//! `<RichTextArea>` — a scrollable `UITextView` whose model value is HTML.
//!
//! `Text` is imported with Foundation/UIKit's HTML document importer and
//! installed as the text view's attributed text. A user edit is serialised
//! back to HTML with the same document API and reported as
//! [`Event::TextChanged`]. The backend's `suppress_echo` flag hides the change
//! notification a programmatic `setAttributedText:` would otherwise produce,
//! and the previous flag is restored so nested writes keep working.
//!
//! Writing the HTML the model just echoed back is skipped: the serialised HTML
//! is remembered in `backend.texts`, so rebuilding the attributed string for
//! the same document would only move the caret.

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSAttributedString, NSData, NSDictionary, NSObject, NSObjectProtocol, NSRange, NSURL,
};
use objc2_ui_kit::{
    NSAttributedStringDocumentAttributeKey, NSAttributedStringDocumentFormats,
    NSAttributedStringDocumentReadingOptionKey, NSDocumentTypeDocumentAttribute,
    NSDocumentTypeDocumentOption, NSHTMLTextDocumentType, UIColor, UIDataDetectorTypes,
    UIEdgeInsets, UIFont, UIScrollViewDelegate, UITextAutocapitalizationType,
    UITextAutocorrectionType, UITextInputTraits, UITextSmartDashesType,
    UITextSmartInsertDeleteType, UITextSmartQuotesType, UITextSpellCheckingType, UITextView,
    UITextViewDelegate, UIView,
};

struct RichTextAreaDelegateIvars {
    context: CallbackContext,
    id: EltId,
}

define_class!(
    /// Reports user edits of the rich text view as HTML and lets links open.
    // SAFETY: the protocols require main-thread-only use, which the class
    // declares; the ivars are a callback context and an element id, and there
    // is no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RichTextAreaDelegateIvars]
    struct RichTextAreaDelegate;

    impl RichTextAreaDelegate {
        #[unsafe(method(textViewDidChange:))]
        fn text_changed(&self, text_view: &UITextView) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let attributed = text_view.attributedText();
                let html = html_from(&attributed);
                let id = self.ivars().id;
                self.ivars().context.with(|backend| {
                    super::text_area::sync_placeholder(id);
                    if backend.is_echoing() {
                        return;
                    }
                    if backend.texts.get(&id) == Some(&html) {
                        return;
                    }
                    backend.texts.insert(id, html.clone());
                    backend.fire_event(id, Event::TextChanged(html));
                });
            });
        }

        #[unsafe(method(textViewDidBeginEditing:))]
        fn text_view_began_editing(&self, _text_view: &UITextView) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            let id = self.ivars().id;
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    if backend.id_of_target(object) == Some(id) {
                        backend.on_widget_focus_begin(id);
                    }
                });
            });
        }

        #[unsafe(method(textViewDidEndEditing:))]
        fn text_view_ended_editing(&self, _text_view: &UITextView) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            let id = self.ivars().id;
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    if backend.id_of_target(object) == Some(id) {
                        backend.on_widget_focus_end(id);
                    }
                });
            });
        }

        // UIKit replaced this with `primaryActionForTextItem:`, but the older
        // delegate hook is still consulted and avoids pulling in the newer
        // UITextItem/UIMenu surface just to open a link.
        #[allow(deprecated)]
        #[unsafe(method(textView:shouldInteractWithURL:inRange:))]
        fn should_interact_url(
            &self,
            _text_view: &UITextView,
            url: &NSURL,
            _character_range: NSRange,
        ) -> bool {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                if let Some(text) = url.absoluteString() {
                    super::super::open_url(&text.to_string());
                }
            });
            false
        }
    }

    unsafe impl NSObjectProtocol for RichTextAreaDelegate {}
    unsafe impl UIScrollViewDelegate for RichTextAreaDelegate {}
    unsafe impl UITextViewDelegate for RichTextAreaDelegate {}
);

impl RichTextAreaDelegate {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(RichTextAreaDelegateIvars {
            context: CallbackContext::new(backend),
            id,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

targets::impl_backend_callback!(RichTextAreaDelegate);

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let text = UITextView::initWithFrame(
        mtm.alloc::<UITextView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    text.setEditable(true);
    text.setSelectable(true);
    text.setScrollEnabled(true);
    text.setAllowsEditingTextAttributes(true);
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
    text.setDataDetectorTypes(UIDataDetectorTypes::Link);
    super::text_area::install_placeholder(mtm, id, &text);

    let delegate = RichTextAreaDelegate::new(mtm, backend as *mut IosBackend, id);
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
            super::text_area::layout_placeholder_public(id, text_view);
            true
        }
        (PropKind::Placeholder, PropValue::Text(text)) => {
            super::text_area::set_placeholder(id, text_view, text);
            true
        }
        (PropKind::Text, PropValue::Text(html)) => {
            let unchanged = backend.texts.get(&id) == Some(html);
            backend.texts.insert(id, html.clone());
            if unchanged {
                super::text_area::sync_placeholder(id);
                return true;
            }
            let Some(attributed) = html_to_attributed(html) else {
                return true;
            };
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            text_view.setAttributedText(Some(&attributed));
            backend.suppress_echo = previous;
            super::text_area::sync_placeholder(id);
            true
        }
        _ => false,
    }
}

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

/// Parse an HTML document into an attributed string. A document the importer
/// rejects leaves the view unchanged rather than clearing it.
fn html_to_attributed(html: &str) -> Option<Retained<NSAttributedString>> {
    let data = NSData::with_bytes(html.as_bytes());
    // SAFETY: these are immutable UIKit/Foundation document-type constants; the
    // dictionary owns references to the live strings while the importer runs.
    let key: &NSAttributedStringDocumentReadingOptionKey = unsafe { NSDocumentTypeDocumentOption };
    let value: &AnyObject = unsafe { support::as_object(NSHTMLTextDocumentType) };
    let options: Retained<NSDictionary<NSAttributedStringDocumentReadingOptionKey, AnyObject>> =
        NSDictionary::from_slices(&[key], &[value]);
    // SAFETY: the options dictionary contains the HTML document type for the
    // UIKit attributed-string importer and runs on the main thread.
    unsafe {
        NSAttributedString::initWithData_options_documentAttributes_error(
            NSAttributedString::alloc(),
            &data,
            &options,
            None,
        )
    }
    .ok()
}

/// Serialise the whole attributed string as HTML, the format `Text` carries.
fn html_from(attributed: &NSAttributedString) -> String {
    // SAFETY: the document-type key and value are immutable Foundation/UIKit
    // constants, and the dictionary keeps them alive for the call below.
    let key: &NSAttributedStringDocumentAttributeKey = unsafe { NSDocumentTypeDocumentAttribute };
    let value: &AnyObject = unsafe { support::as_object(NSHTMLTextDocumentType) };
    let attributes: Retained<NSDictionary<NSAttributedStringDocumentAttributeKey, AnyObject>> =
        NSDictionary::from_slices(&[key], &[value]);
    let range = NSRange::new(0, attributed.length());
    // SAFETY: main-thread UIKit attributed-string export with a valid range
    // that spans the string and the HTML document attribute dictionary.
    let data = unsafe { attributed.dataFromRange_documentAttributes_error(range, &attributes) };
    match data {
        Ok(data) => String::from_utf8_lossy(&data.to_vec()).into_owned(),
        // Serialisation should not fail for a string that came out of the view
        // itself; plain text is a better answer than dropping the edit.
        Err(_) => attributed.string().to_string(),
    }
}
