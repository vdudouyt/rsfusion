//! `<TextArea>` — an `NSTextView` inside an `NSScrollView`.
//!
//! The text view holds plain text only, mirroring Qt's `QPlainTextEdit`. User
//! edits are reported by the `NSTextViewDelegate`'s `textDidChange:`; the
//! backend's `suppress_echo` filter hides the notification a programmatic
//! `setString:` would otherwise produce. Writing identical text is skipped for
//! the same reason a text field skips it: it would move the caret to the end.
//!
//! `NSScrollView` reports (0, 0) to AppKit's generic measurement, so this
//! module answers [`query`] itself.

use std::cell::Cell;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBorderType, NSScrollView, NSTextDelegate, NSTextView,
    NSTextViewDelegate, NSView,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};

/// Instance data of the text view's delegate: the backend to re-enter and the
/// node the edited text belongs to.
pub(super) struct TextAreaIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl TextAreaIvars {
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
    /// Reports every user edit of the text view as `Event::TextChanged`.
    // SAFETY: NSObject has no subclassing requirements and this class has no
    // `Drop`; the protocols require main-thread-only use, which it declares.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TextAreaIvars]
    pub(super) struct TextAreaDelegate;

    impl TextAreaDelegate {
        #[unsafe(method(textDidChange:))]
        fn text_changed(&self, notification: &NSNotification) {
            let Some(object) = notification.object() else {
                return;
            };
            let text_view: Retained<NSTextView> = unsafe { Retained::cast_unchecked(object) };
            let text = text_view.string().to_string();
            self.ivars().with(|backend, id| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(id, Event::TextChanged(text));
            });
        }
    }

    unsafe impl NSObjectProtocol for TextAreaDelegate {}
    unsafe impl NSTextDelegate for TextAreaDelegate {}
    unsafe impl NSTextViewDelegate for TextAreaDelegate {}
);

impl TextAreaDelegate {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(TextAreaIvars::new(backend, id));
        unsafe { msg_send![super(this), init] }
    }
}

/// The size a text area asks for. `NSScrollView` reports (0, 0), so the module
/// answers instead of falling back to the backend's generic table.
pub(super) fn query(
    _backend: &AppKitBackend,
    _id: EltId,
    _view: &NSView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (240, 100),
        QueryKind::MinSizeHint => (120, 48),
    })
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let mtm = backend.mtm();
    let scroll = NSScrollView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0)),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setBorderType(NSBorderType::BezelBorder);
    scroll.setDrawsBackground(true);
    scroll.setAutohidesScrollers(true);

    let text = NSTextView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(240.0, 100.0)),
    );
    text.setEditable(true);
    text.setRichText(false);
    text.setVerticallyResizable(true);
    text.setHorizontallyResizable(false);
    text.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    text.setTextContainerInset(NSSize::new(4.0, 4.0));
    // A plain editor under our own scroll view: AppKit's automatic quote and
    // spelling substitutions would change the string the user typed.
    text.setAutomaticQuoteSubstitutionEnabled(false);
    text.setAutomaticDashSubstitutionEnabled(false);
    text.setAutomaticTextReplacementEnabled(false);
    text.setAutomaticSpellingCorrectionEnabled(false);

    scroll.setDocumentView(Some(&text));

    let delegate = TextAreaDelegate::new(mtm, backend as *mut AppKitBackend, id);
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
        (PropKind::Text, PropValue::Text(text)) => {
            // Writing the same string back would move the caret to the end:
            // a no-op only when the backend itself sent that string last.
            let unchanged = backend.texts.get(&id) == Some(text);
            backend.texts.insert(id, text.clone());
            if unchanged {
                return true;
            }
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            text_view.setString(&support::ns_string(text));
            backend.suppress_echo = previous;
            true
        }
        _ => false,
    }
}
