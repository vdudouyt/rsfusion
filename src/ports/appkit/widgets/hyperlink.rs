//! `<Hyperlink>` — an `NSTextField` label whose text is a link.
//!
//! The `Text` string is both what the user sees and — because no `PropKind`
//! carries the declaration's `href` yet — the URL to open. The link look (blue,
//! underlined) is applied through `NSLinkAttributeName` plus the colour and
//! underline attributes, which is what QA1487 says an `NSTextField` needs.
//!
//! Clicking is handled by the field's delegate's
//! `textView:clickedOnLink:atIndex:`. `NSWorkspace` is not enabled as an
//! `objc2-app-kit` feature in `Cargo.toml`, so `openURL:` is reached through a
//! runtime class lookup rather than the generated binding; the manifest stays
//! untouched.

use super::super::{support, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSColor, NSControlTextEditingDelegate, NSForegroundColorAttributeName, NSLinkAttributeName,
    NSTextDelegate, NSTextField, NSTextFieldDelegate, NSTextView, NSTextViewDelegate,
    NSUnderlineStyleAttributeName, NSView,
};
use objc2_foundation::{
    NSAttributedString, NSMutableAttributedString, NSNumber, NSObject, NSObjectProtocol, NSRange,
    NSString, NSUInteger, NSURL,
};

define_class!(
    /// Opens the clicked link with the workspace's default application.
    // SAFETY: NSObject has no subclassing requirements and this class has no
    // `Drop`; every protocol in the chain requires main-thread-only use, which
    // the class declares.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    pub(super) struct HyperlinkDelegate;

    impl HyperlinkDelegate {
        #[unsafe(method(textView:clickedOnLink:atIndex:))]
        fn clicked_on_link(
            &self,
            _text_view: &NSTextView,
            link: &AnyObject,
            _char_index: NSUInteger,
        ) -> Bool {
            let Some(target) = link_string(link) else {
                return Bool::NO;
            };
            open_url(&target).into()
        }
    }

    unsafe impl NSObjectProtocol for HyperlinkDelegate {}
    unsafe impl NSControlTextEditingDelegate for HyperlinkDelegate {}
    unsafe impl NSTextFieldDelegate for HyperlinkDelegate {}
    unsafe impl NSTextDelegate for HyperlinkDelegate {}
    unsafe impl NSTextViewDelegate for HyperlinkDelegate {}
);

impl HyperlinkDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let mtm = backend.mtm();
    let field = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    // QA1487: both are needed, or a hyperlink will not accept a mouse-down.
    field.setSelectable(true);
    field.setEditable(false);
    field.setAllowsEditingTextAttributes(true);
    field.setBezeled(false);
    field.setDrawsBackground(false);

    let delegate = HyperlinkDelegate::new(mtm);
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
        (PropKind::Text, PropValue::Text(text)) => {
            // The label is never edited, so writing the same string again is
            // only wasted layout; skip it like the other text widgets do.
            let unchanged = backend.texts.get(&id) == Some(text);
            backend.texts.insert(id, text.clone());
            if unchanged {
                return true;
            }
            let attributed = link_text(text);
            field.setAttributedStringValue(&attributed);
            true
        }
        _ => false,
    }
}

/// A blue, underlined string carrying the link attribute. The URL is the text
/// itself: `href` is parse-validated by the macro but reaches no backend.
fn link_text(text: &str) -> Retained<NSAttributedString> {
    let string = support::ns_string(text);
    let attributed =
        NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &string);
    let length = attributed.length();
    if length > 0 {
        let range = NSRange::from(0..length);
        let url = NSURL::URLWithString(&string);
        let color = NSColor::linkColor();
        let underline = NSNumber::numberWithInt(1);
        unsafe {
            match &url {
                Some(url) => {
                    attributed.addAttribute_value_range(NSLinkAttributeName, as_object(url), range);
                }
                None => {
                    attributed.addAttribute_value_range(
                        NSLinkAttributeName,
                        as_object(&string),
                        range,
                    );
                }
            }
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

/// The click carries whatever object the `NSLinkAttributeName` attribute held.
fn link_string(link: &AnyObject) -> Option<String> {
    if let Some(text) = link.downcast_ref::<NSString>() {
        return Some(text.to_string());
    }
    if let Some(url) = link.downcast_ref::<NSURL>() {
        return url.absoluteString().map(|text| text.to_string());
    }
    None
}

/// `[[NSWorkspace sharedWorkspace] openURL:]` without the crate feature.
///
/// `NSWorkspace` is not in the manifest's `objc2-app-kit` feature list, and the
/// manifest is shared by every widget module. The class is still present in
/// AppKit, so a dynamic lookup keeps the click working without touching it.
fn open_url(text: &str) -> bool {
    let Some(url) = NSURL::URLWithString(&support::ns_string(text)) else {
        return false;
    };
    unsafe {
        let Some(class) = AnyClass::get(c"NSWorkspace") else {
            return false;
        };
        let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
        if workspace.is_null() {
            return false;
        }
        let opened: bool = msg_send![workspace, openURL: &*url];
        opened
    }
}

/// The attributed-string API takes its attribute values untyped.
fn as_object<T: objc2::Message>(object: &Retained<T>) -> &AnyObject {
    unsafe { &*(Retained::as_ptr(object) as *const AnyObject) }
}
