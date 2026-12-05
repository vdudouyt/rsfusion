//! Colour chooser.
//!
//! Deviation from Qt: `QColorDialog::getColor` is a modal dialog that returns
//! the picked colour. macOS has no such control — the native `NSColorPanel` is
//! a single shared, non-modal panel (`NSColorPanel::sharedColorPanel`) that
//! other colour wells across the application also drive. Wrapping it in a
//! modal run loop would make every well in the process share one selection and
//! would leave event handling very fragile while the alert is up.
//!
//! The adaptation is a modal `NSAlert` whose accessory view is an `NSColorWell`
//! seeded from the caller's colour. Clicking the well still brings up the
//! shared `NSColorPanel` (that is how AppKit colour wells work), but the
//! *confirmation* is the alert's OK button and the panel is ordered out when
//! the alert finishes. `Color::Inherit` has no concrete value and is seeded as
//! black, matching the Qt port.

use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSColor, NSColorPanel, NSColorSpace, NSColorWell, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::super::support::ns_string;
use super::super::AppKitBackend;
use crate::types::Color;

pub(super) fn pick(backend: &AppKitBackend, initial: Color) -> Option<Color> {
    let mtm = backend.mtm();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns_string("Select Colour"));
    alert.setInformativeText(&ns_string("Click the swatch to open the colour panel."));
    alert.addButtonWithTitle(&ns_string("OK"));
    alert.addButtonWithTitle(&ns_string("Cancel"));

    let accessory = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(220.0, 44.0)),
    );
    let well = NSColorWell::new(mtm);
    well.setFrame(NSRect::new(NSPoint::new(0.0, 8.0), NSSize::new(80.0, 28.0)));
    well.setColor(&to_ns_color(initial));
    accessory.addSubview(&well);
    alert.setAccessoryView(Some(&accessory));

    let accepted = alert.runModal() == NSAlertFirstButtonReturn;
    let chosen = if accepted {
        Some(from_ns_color(&well.color()))
    } else {
        None
    };

    // The well may have opened the shared panel. It is application-wide, so
    // close it rather than leave it hovering over the now-dismissed alert.
    if NSColorPanel::sharedColorPanelExists(mtm) {
        NSColorPanel::sharedColorPanel(mtm).orderOut(None);
    }
    chosen
}

/// `Inherit` has no concrete colour of its own; seed it with opaque black, as
/// the Qt port does.
fn to_ns_color(color: Color) -> objc2::rc::Retained<NSColor> {
    match color {
        Color::Inherit | Color::Black => NSColor::blackColor(),
        Color::White => NSColor::whiteColor(),
        Color::Red => NSColor::redColor(),
        Color::Green => NSColor::greenColor(),
        Color::Blue => NSColor::blueColor(),
        Color::Custom(r, g, b) => NSColor::colorWithSRGBRed_green_blue_alpha(
            r as f64 / 255.0,
            g as f64 / 255.0,
            b as f64 / 255.0,
            1.0,
        ),
    }
}

/// Collapse the picked RGB triple back onto the named palette variants; every
/// other colour is `Custom`.
fn from_ns_color(color: &NSColor) -> Color {
    // Component accessors raise for pattern colours; convert to sRGB first.
    let Some(rgb) = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) else {
        return Color::Black;
    };
    let component = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    match (
        component(rgb.redComponent()),
        component(rgb.greenComponent()),
        component(rgb.blueComponent()),
    ) {
        (0, 0, 0) => Color::Black,
        (255, 255, 255) => Color::White,
        (255, 0, 0) => Color::Red,
        (0, 255, 0) => Color::Green,
        (0, 0, 255) => Color::Blue,
        (r, g, b) => Color::Custom(r, g, b),
    }
}
