//! `<Hyperlink>` — a clickable `NSTextField` label.
//!
//! The label draws link-colored underlined text and handles clicks itself
//! instead of opening AppKit's field editor. Selecting a native link would
//! create a field editor on click, which changes the label's font/selection
//! appearance. The custom field also installs a pointing-hand cursor rect over
//! its bounds.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSColor, NSCursor, NSEvent, NSFont, NSFontAttributeName, NSForegroundColorAttributeName,
    NSLineBreakMode, NSTextAlignment, NSTextField, NSUnderlineStyleAttributeName, NSView,
};
use objc2_foundation::{
    NSAttributedString, NSMutableAttributedString, NSNumber, NSObjectProtocol, NSPoint, NSRange,
    NSRect, NSSize,
};

thread_local! {
    /// Optional explicit link color from `fgcolor=`.
    static FG_COLORS: RefCell<HashMap<EltId, Color>> = RefCell::new(HashMap::new());
}

/// Back-pointer to the backend and the element id for click reporting.
struct HyperlinkIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl HyperlinkIvars {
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
    /// A label that reports clicks and shows a pointing-hand cursor.
    // SAFETY: `NSTextField` requires main-thread use, which the class declares,
    // and the class has no `Drop`; every callback is main-thread-driven.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[ivars = HyperlinkIvars]
    struct HyperlinkField;

    impl HyperlinkField {
        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let _: () = unsafe { msg_send![super(self), resetCursorRects] };
            self.addCursorRect_cursor(self.bounds(), &NSCursor::pointingHandCursor());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            self.ivars().with(|backend, id| {
                backend.fire_event(id, Event::Clicked);
            });
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: &NSEvent) -> bool {
            true
        }
    }

    unsafe impl NSObjectProtocol for HyperlinkField {}
);

impl HyperlinkField {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(HyperlinkIvars::new(backend, id));
        let field: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0))
            ]
        };
        field.setBezeled(false);
        field.setBordered(false);
        field.setDrawsBackground(false);
        field.setEditable(false);
        field.setSelectable(false);
        field.setLineBreakMode(NSLineBreakMode::ByClipping);
        field.setAlignment(NSTextAlignment::Natural);
        field
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let mtm = backend.mtm();
    FG_COLORS.with(|colors| {
        colors.borrow_mut().remove(&id);
    });
    let field = HyperlinkField::new(mtm, backend as *mut AppKitBackend, id);
    parent.addSubview(&field);
    Retained::into_super(Retained::into_super(Retained::into_super(field)))
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(field) = view.downcast_ref::<NSTextField>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::centered_frame(
                view,
                *rect,
                backend.content_height(),
            ));
            if let Some(window) = view.window() {
                window.invalidateCursorRectsForView(view);
            }
            true
        }
        (PropKind::Text, PropValue::Text(text)) => {
            // The label is never edited, so writing the same string again is
            // only wasted layout; skip it like the other text widgets do.
            let unchanged = backend.texts.get(&id) == Some(text);
            backend.texts.insert(id, text.clone());
            if unchanged {
                return true;
            }
            let color = FG_COLORS.with(|colors| colors.borrow().get(&id).copied());
            let font = field.font();
            let attributed = link_text(text, color, font.as_deref());
            field.setAttributedStringValue(&attributed);
            true
        }
        (PropKind::Href, PropValue::Text(_)) => {
            // The runner reads `href` from the widget tree when a click fires;
            // the native label only needs the link appearance.
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let color = (*color != Color::Inherit).then_some(*color);
            FG_COLORS.with(|colors| {
                if let Some(color) = color {
                    colors.borrow_mut().insert(id, color);
                } else {
                    colors.borrow_mut().remove(&id);
                }
            });
            let text = backend.texts.get(&id).cloned().unwrap_or_default();
            let font = field.font();
            let attributed = link_text(&text, color, font.as_deref());
            field.setAttributedStringValue(&attributed);
            true
        }
        _ => false,
    }
}

/// The label's attributed string: link-colored, underlined, and carrying an
/// explicit font so AppKit never falls back to another font.
fn link_text(
    text: &str,
    fg: Option<Color>,
    font: Option<&NSFont>,
) -> Retained<NSAttributedString> {
    let string = support::ns_string(text);
    let attributed =
        NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &string);
    let length = attributed.length();
    if length > 0 {
        let range = NSRange::from(0..length);
        let color = fg
            .map(support::ns_color)
            .unwrap_or_else(NSColor::linkColor);
        let underline = NSNumber::numberWithInt(1);
        unsafe {
            attributed.addAttribute_value_range(
                NSForegroundColorAttributeName,
                as_object(&color),
                range,
            );
            attributed.addAttribute_value_range(
                NSUnderlineStyleAttributeName,
                as_object(&underline),
                range,
            );
            if let Some(font) = font {
                let object = &*(font as *const NSFont as *const AnyObject);
                attributed.addAttribute_value_range(NSFontAttributeName, object, range);
            }
        }
    }
    Retained::into_super(attributed)
}

/// The attributed-string API takes its attribute values untyped.
fn as_object<T: objc2::Message>(object: &Retained<T>) -> &AnyObject {
    unsafe { &*(Retained::as_ptr(object) as *const AnyObject) }
}
