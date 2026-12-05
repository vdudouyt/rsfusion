//! Font chooser.
//!
//! Deviation from Qt: `QFontDialog::getFont` is modal and returns a `Font`.
//! macOS's native `NSFontPanel` is a shared, non-modal panel coordinated by
//! `NSFontManager`; it edits one "selected font" for the whole application and
//! has no OK/Cancel of its own. Driving it from a modal alert would leave the
//! panel's target/action wired to a closed window.
//!
//! The modal adaptation uses an `NSAlert` with an accessory view built from
//! `NSFontManager`'s font-family list plus a size field and bold/italic/
//! underline/strikeout checkboxes. Every value maps directly onto
//! [`crate::types::Font`]; the alert's OK button is the confirmation the font
//! panel does not provide. The typeface (face) is not selectable separately —
//! the public `Font` type has no "face" field either, so family + traits is the
//! complete mapping.

use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSButton, NSControlStateValueOff, NSControlStateValueOn,
    NSFontManager, NSPopUpButton, NSTextField, NSView,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use super::super::support::ns_string;
use super::super::AppKitBackend;
use crate::types::Font;

const MIN_POINT_SIZE: i32 = 1;
const MAX_POINT_SIZE: i32 = 512;

pub(super) fn pick(backend: &AppKitBackend, initial: Font) -> Option<Font> {
    let mtm = backend.mtm();
    let manager = NSFontManager::sharedFontManager(mtm);

    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns_string("Select Font"));
    alert.addButtonWithTitle(&ns_string("OK"));
    alert.addButtonWithTitle(&ns_string("Cancel"));

    let accessory = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 118.0)),
    );

    // Family list, with a deterministic fallback when the caller's family is
    // not installed (the examples use "Sans Serif", which is not a macOS
    // family name).
    let families: Vec<String> = manager
        .availableFontFamilies()
        .iter()
        .map(|family| family.to_string())
        .collect();
    let titles: Vec<objc2::rc::Retained<NSString>> =
        families.iter().map(|family| ns_string(family)).collect();

    let family = NSPopUpButton::new(mtm);
    family.setFrame(NSRect::new(
        NSPoint::new(0.0, 90.0),
        NSSize::new(320.0, 26.0),
    ));
    family.addItemsWithTitles(&NSArray::from_retained_slice(&titles));
    if let Some(index) = family_index(&families, &initial.family) {
        family.selectItemAtIndex(index as isize);
    }
    accessory.addSubview(&family);

    let size_label = NSTextField::labelWithString(&ns_string("Size:"), mtm);
    size_label.setFrame(NSRect::new(
        NSPoint::new(0.0, 62.0),
        NSSize::new(36.0, 20.0),
    ));
    accessory.addSubview(&size_label);

    let size = NSTextField::textFieldWithString(&ns_string(&initial.point_size.to_string()), mtm);
    size.setFrame(NSRect::new(
        NSPoint::new(40.0, 60.0),
        NSSize::new(56.0, 24.0),
    ));
    accessory.addSubview(&size);

    let bold = checkbox(mtm, "Bold", initial.bold);
    bold.setFrame(NSRect::new(
        NSPoint::new(110.0, 58.0),
        NSSize::new(70.0, 24.0),
    ));
    accessory.addSubview(&bold);

    let italic = checkbox(mtm, "Italic", initial.italic);
    italic.setFrame(NSRect::new(
        NSPoint::new(184.0, 58.0),
        NSSize::new(70.0, 24.0),
    ));
    accessory.addSubview(&italic);

    let underline = checkbox(mtm, "Underline", initial.underline);
    underline.setFrame(NSRect::new(
        NSPoint::new(0.0, 24.0),
        NSSize::new(110.0, 24.0),
    ));
    accessory.addSubview(&underline);

    let strikeout = checkbox(mtm, "Strikeout", initial.strikeout);
    strikeout.setFrame(NSRect::new(
        NSPoint::new(114.0, 24.0),
        NSSize::new(110.0, 24.0),
    ));
    accessory.addSubview(&strikeout);

    alert.setAccessoryView(Some(&accessory));
    if alert.runModal() != NSAlertFirstButtonReturn {
        return None;
    }

    let chosen_family = family
        .titleOfSelectedItem()
        .map(|title| title.to_string())
        .filter(|family| !family.is_empty())
        .unwrap_or_else(|| initial.family.clone());
    let point_size = size
        .stringValue()
        .to_string()
        .trim()
        .parse::<i32>()
        .ok()
        .filter(|value| (MIN_POINT_SIZE..=MAX_POINT_SIZE).contains(value))
        .unwrap_or(initial.point_size);

    Some(Font {
        family: chosen_family,
        point_size,
        bold: bold.state() == NSControlStateValueOn,
        italic: italic.state() == NSControlStateValueOn,
        underline: underline.state() == NSControlStateValueOn,
        strikeout: strikeout.state() == NSControlStateValueOn,
    })
}

fn family_index(families: &[String], wanted: &str) -> Option<usize> {
    families
        .iter()
        .position(|family| family == wanted)
        .or_else(|| families.iter().position(|family| family == "Helvetica"))
        .or_else(|| (!families.is_empty()).then_some(0))
}

fn checkbox(
    mtm: objc2::MainThreadMarker,
    title: &str,
    checked: bool,
) -> objc2::rc::Retained<NSButton> {
    // SAFETY: a checkbox without target/action is a read-only control; its
    // state is read after `runModal` returns.
    let button =
        unsafe { NSButton::checkboxWithTitle_target_action(&ns_string(title), None, None, mtm) };
    button.setState(if checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    button
}
