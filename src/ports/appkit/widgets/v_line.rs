//! `<VLine>` — a vertical hairline separator.
//!
//! `NSBox`'s separator style draws along its width, which is fine for
//! [`super::h_line`] but wrong here: the layout shares a row's surplus among
//! every column when nothing in it expands (`layout::distribute`), so a
//! `VLine` can easily be handed a wide rectangle. A custom view draws the line
//! down the middle of whatever width it gets, in the native `separatorColor`,
//! so it stays vertical and appearance-aware.
//!
//! Qt's `QFrame` with `VLine`/`Sunken` is the analogue. There is nothing
//! widget-specific to configure from a prop, so `apply` leaves every message to
//! the shared handler.

use super::super::AppKitBackend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBezierPath, NSColor, NSView};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize};

define_class!(
    /// The drawing surface of one vertical line.
    // SAFETY: `NSView` has no subclassing requirements beyond main-thread use,
    // which the class declares, and it has no `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct VerticalLineView;

    impl VerticalLineView {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let line = NSRect::new(
                NSPoint::new((bounds.size.width / 2.0).floor(), 0.0),
                NSSize::new(1.0, bounds.size.height),
            );
            NSColor::separatorColor().setFill();
            NSBezierPath::fillRect(line);
        }
    }

    unsafe impl NSObjectProtocol for VerticalLineView {}
);

impl VerticalLineView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        let view: Retained<Self> = unsafe {
            msg_send![
                super(this),
                initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0))
            ]
        };
        view
    }
}

pub(super) fn create(backend: &mut AppKitBackend, _id: EltId, parent: &NSView) -> Retained<NSView> {
    let line = VerticalLineView::new(backend.mtm());
    parent.addSubview(&line);
    Retained::into_super(line)
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    _id: EltId,
    _view: &NSView,
    _prop: PropKind,
    _value: &PropValue,
) -> bool {
    false
}
