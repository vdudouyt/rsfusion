//! `<GroupBox>` — a native `NSBox` in its primary (framed) style.
//!
//! Qt's `QGroupBox` is a rectangular frame with the title cut into its top
//! edge; `NSBox` with `NSBoxPrimary` and an `AtTop` title position is the
//! AppKit control that matches. The box is decoration only: WidgetLab keeps a
//! flat native hierarchy, so the group's children are siblings laid out on
//! top of it rather than views inside it. `NSBox`'s own content view and
//! margins are therefore never used.
//!
//! The title arrives as `Title` (the declarative `label=`/`title=` bindings
//! both emit it), which the shared prop handler only applies to windows, so
//! this module consumes it. `Text` is accepted as well because it is the same
//! piece of state and nothing else on a group box can mean it.

use super::super::{support, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_app_kit::{NSBox, NSBoxType, NSTitlePosition, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(super) fn create(backend: &mut AppKitBackend, _id: EltId, parent: &NSView) -> Retained<NSView> {
    let group = NSBox::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    group.setBoxType(NSBoxType::Primary);
    // `NSBoxPrimary` defaults to this, but spelling it out keeps the title
    // above the frame even if the default changes.
    group.setTitlePosition(NSTitlePosition::AtTop);
    parent.addSubview(&group);
    Retained::into_super(group)
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(group) = view.downcast_ref::<NSBox>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Title, PropValue::Text(title)) | (PropKind::Text, PropValue::Text(title)) => {
            group.setTitle(&support::ns_string(title));
            true
        }
        // Geometry, visibility, tooltip and the rest stay with the shared
        // handler.
        _ => false,
    }
}
