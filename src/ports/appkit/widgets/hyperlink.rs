//! `<Hyperlink>` — an `NSTextField` label whose text is a link.
//!
//! The `Text` string is both what the user sees and — because no `PropKind`
//! carries the declaration's `href` yet — the URL to open. The link look (blue,
//! underlined) is applied through `NSLinkAttributeName` plus the colour and
//! underline attributes, which is what QA1487 says an `NSTextField` needs.
//!
//! Clicking is handled by the field's delegate's
//! `textView:clickedOnLink:atIndex:`, which hands the URL to `NSWorkspace`.

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::targets::TargetIvars;
use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSColor, NSControlTextEditingDelegate, NSForegroundColorAttributeName, NSLinkAttributeName,
    NSTextDelegate, NSTextField, NSTextFieldDelegate, NSTextView, NSTextViewDelegate,
    NSUnderlineStyleAttributeName, NSView,
};
use objc2_foundation::{
    NSAttributedString, NSMutableAttributedString, NSNumber, NSObject, NSObjectProtocol, NSRange,
    NSString, NSUInteger, NSURL,
};

thread_local! {
    /// The URL each `<Hyperlink>` was last given. It may arrive before or after
    /// the text, so both messages rebuild the label from this plus `texts`.
    static HREFS: RefCell<HashMap<EltId, String>> = RefCell::new(HashMap::new());
    /// Optional explicit link color from `fgcolor=`.
    static FG_COLORS: RefCell<HashMap<EltId, Color>> = RefCell::new(HashMap::new());
}

define_class!(
    /// Reports a clicked link to the runner, which invokes `onclick` or opens
    /// the href as the fallback.
    // SAFETY: NSObject has no subclassing requirements and this class has no
    // `Drop`; every protocol in the chain requires main-thread-only use, which
    // the class declares.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct HyperlinkDelegate;

    impl HyperlinkDelegate {
        #[unsafe(method(textView:clickedOnLink:atIndex:))]
        fn clicked_on_link(
            &self,
            _text_view: &NSTextView,
            _link: &AnyObject,
            _char_index: NSUInteger,
        ) -> Bool {
            let target = self as *const Self as usize;
            self.ivars().with(|backend| {
                backend.fire_target_event(target, Event::Clicked);
            });
            Bool::YES
        }
    }

    unsafe impl NSObjectProtocol for HyperlinkDelegate {}
    unsafe impl NSControlTextEditingDelegate for HyperlinkDelegate {}
    unsafe impl NSTextFieldDelegate for HyperlinkDelegate {}
    unsafe impl NSTextDelegate for HyperlinkDelegate {}
    unsafe impl NSTextViewDelegate for HyperlinkDelegate {}
);

impl HyperlinkDelegate {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(TargetIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let mtm = backend.mtm();
    HREFS.with(|hrefs| {
        hrefs.borrow_mut().remove(&id);
    });
    FG_COLORS.with(|colors| {
        colors.borrow_mut().remove(&id);
    });
    let field = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    // QA1487: both are needed, or a hyperlink will not accept a mouse-down.
    field.setSelectable(true);
    field.setEditable(false);
    field.setAllowsEditingTextAttributes(true);
    field.setBezeled(false);
    field.setDrawsBackground(false);

    let delegate = HyperlinkDelegate::new(mtm, backend as *mut AppKitBackend);
    unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    backend.retain_target(id, delegate);

    parent.addSubview(&field);
    Retained::into_super(Retained::into_super(field))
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
            let href = HREFS.with(|hrefs| hrefs.borrow().get(&id).cloned());
            let color = FG_COLORS.with(|colors| colors.borrow().get(&id).copied());
            let attributed = link_text(text, href.as_deref(), color);
            field.setAttributedStringValue(&attributed);
            true
        }
        (PropKind::Href, PropValue::Text(url)) => {
            HREFS.with(|hrefs| {
                hrefs.borrow_mut().insert(id, url.clone());
            });
            let text = backend.texts.get(&id).cloned().unwrap_or_default();
            let color = FG_COLORS.with(|colors| colors.borrow().get(&id).copied());
            let attributed = link_text(&text, Some(url), color);
            field.setAttributedStringValue(&attributed);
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
            let href = HREFS.with(|hrefs| hrefs.borrow().get(&id).cloned());
            let attributed = link_text(&text, href.as_deref(), color);
            field.setAttributedStringValue(&attributed);
            true
        }
        _ => false,
    }
}

/// The label's attributed string. A callback-only Hyperlink (no `href`) still
/// gets an inert `#` anchor so AppKit reports the click.
fn link_text(
    text: &str,
    href: Option<&str>,
    fg: Option<Color>,
) -> Retained<NSAttributedString> {
    let string = support::ns_string(text);
    let attributed =
        NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &string);
    let length = attributed.length();
    let target = href.filter(|href| !href.is_empty()).unwrap_or("#");
    let url = NSURL::URLWithString(&support::ns_string(target));
    if let (Some(url), true) = (url, length > 0) {
        let range = NSRange::from(0..length);
        let color = fg
            .map(support::ns_color)
            .unwrap_or_else(NSColor::linkColor);
        let underline = NSNumber::numberWithInt(1);
        unsafe {
            attributed.addAttribute_value_range(NSLinkAttributeName, as_object(&url), range);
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
        }
    }
    Retained::into_super(attributed)
}

/// The attributed-string API takes its attribute values untyped.
fn as_object<T: objc2::Message>(object: &Retained<T>) -> &AnyObject {
    unsafe { &*(Retained::as_ptr(object) as *const AnyObject) }
}
