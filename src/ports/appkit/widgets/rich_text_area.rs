//! `<RichTextArea>` — a rich `NSTextView` inside an `NSScrollView`.
//!
//! Unlike [`super::text_area`], the model value is HTML. `Text` is parsed with
//! `NSAttributedString`'s HTML importer and installed in the view's text
//! storage; a user edit is serialised back to HTML with the same document type
//! and reported as [`Event::TextChanged`]. The backend's `suppress_echo` flag
//! hides the change notification a programmatic write would otherwise produce,
//! and the previous flag is restored so nested writes keep working.
//!
//! Writing the string the model just sent back is skipped: rebuilding the
//! attributed string would move the caret to the top of the document.

use std::cell::Cell;

use super::super::AppKitBackend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAttributedStringAppKitDocumentFormats, NSAttributedStringDocumentFormats,
    NSAutoresizingMaskOptions, NSBorderType, NSDocumentTypeDocumentAttribute,
    NSHTMLTextDocumentType, NSScrollView, NSTextDelegate, NSTextStorage, NSTextView,
    NSTextViewDelegate, NSView,
};
use objc2_foundation::{
    NSAttributedString, NSData, NSDictionary, NSNotification, NSObject, NSObjectProtocol, NSPoint,
    NSRange, NSRect, NSSize,
};

/// Instance data of the text view's delegate: the backend to re-enter and the
/// node the edited HTML belongs to.
pub(super) struct RichTextAreaIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl RichTextAreaIvars {
    fn new(backend: *mut AppKitBackend, id: EltId) -> Self {
        Self {
            backend: Cell::new(backend as usize),
            id,
        }
    }

    fn with(&self, f: impl FnOnce(&mut AppKitBackend, EltId)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) }, self.id);
    }
}

define_class!(
    /// Reports every user edit of the rich text view as HTML.
    // SAFETY: the protocols require main-thread-only use, which the class
    // declares; the ivars are an integer and an id, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = RichTextAreaIvars]
    pub(super) struct RichTextAreaDelegate;

    impl RichTextAreaDelegate {
        #[unsafe(method(textDidChange:))]
        fn text_changed(&self, notification: &NSNotification) {
            let Some(object) = notification.object() else {
                return;
            };
            let text_view: Retained<NSTextView> = unsafe { Retained::cast_unchecked(object) };
            let Some(storage) = (unsafe { text_view.textStorage() }) else {
                return;
            };
            let html = html_from(&storage);
            self.ivars().with(|backend, id| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(id, Event::TextChanged(html));
            });
        }
    }

    unsafe impl NSObjectProtocol for RichTextAreaDelegate {}
    unsafe impl NSTextDelegate for RichTextAreaDelegate {}
    unsafe impl NSTextViewDelegate for RichTextAreaDelegate {}
);

impl RichTextAreaDelegate {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(RichTextAreaIvars::new(backend, id));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let mtm = backend.mtm();
    let scroll = NSScrollView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 160.0)),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setBorderType(NSBorderType::BezelBorder);
    scroll.setDrawsBackground(true);
    scroll.setAutohidesScrollers(true);

    let text = NSTextView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 160.0)),
    );
    text.setEditable(true);
    text.setRichText(true);
    text.setVerticallyResizable(true);
    text.setHorizontallyResizable(false);
    text.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    text.setTextContainerInset(NSSize::new(4.0, 4.0));
    text.setAllowsUndo(true);

    scroll.setDocumentView(Some(&text));

    let delegate = RichTextAreaDelegate::new(mtm, backend as *mut AppKitBackend, id);
    text.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    backend.retain_target(id, delegate);

    parent.addSubview(&scroll);
    Retained::into_super(scroll)
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(scroll) = view.downcast_ref::<NSScrollView>() else {
        return false;
    };
    let Some(document) = scroll.documentView() else {
        return false;
    };
    let Some(text_view) = document.downcast_ref::<NSTextView>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Text, PropValue::Text(html)) => {
            // The model echoes back exactly the HTML this port reported, and
            // rebuilding the storage for it would reset the caret.
            let unchanged = backend.texts.get(&id) == Some(html);
            backend.texts.insert(id, html.clone());
            if unchanged {
                return true;
            }
            let Some(attributed) = html_to_attributed(html) else {
                return true;
            };
            let Some(storage) = (unsafe { text_view.textStorage() }) else {
                return true;
            };
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            storage.setAttributedString(&attributed);
            backend.suppress_echo = previous;
            true
        }
        _ => false,
    }
}

/// Parse HTML into an attributed string. A document the importer rejects leaves
/// the view unchanged rather than clearing it.
fn html_to_attributed(html: &str) -> Option<Retained<NSAttributedString>> {
    let data = NSData::with_bytes(html.as_bytes());
    unsafe {
        NSAttributedString::initWithHTML_documentAttributes(
            NSAttributedString::alloc(),
            &data,
            None,
        )
    }
}

/// Serialise the whole text storage as HTML, the format `Text` carries.
fn html_from(storage: &NSTextStorage) -> String {
    let attributes = unsafe {
        NSDictionary::from_slices(
            &[NSDocumentTypeDocumentAttribute],
            &[as_object(NSHTMLTextDocumentType)],
        )
    };
    let range = NSRange::new(0, storage.length());
    let data = unsafe { storage.dataFromRange_documentAttributes_error(range, &attributes) };
    match data {
        Ok(data) => String::from_utf8_lossy(&data.to_vec()).into_owned(),
        // Serialisation should not fail for a string that came out of the view
        // itself; plain text is a better answer than dropping the edit.
        Err(_) => storage.string().to_string(),
    }
}

/// Erase the static type of an object for an untyped dictionary value.
fn as_object<T: objc2::Message>(object: &T) -> &AnyObject {
    unsafe { &*(object as *const T as *const AnyObject) }
}
