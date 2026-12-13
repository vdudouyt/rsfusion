//! File and directory panels, plus the general pasteboard.
//!
//! `NSOpenPanel`/`NSSavePanel` are the native panels; their `runModal` loop is
//! the direct counterpart of Qt's `QFileDialog::getOpenFileName` family. The
//! public API passes filters as free-form text ("Images (*.png *.jpg)") while
//! the panel wants bare extensions, so [`parse_extensions`] extracts the
//! `*.ext` patterns and anything it does not understand is left unfiltered.

use super::super::support::ns_string;
use super::super::AppKitBackend;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSModalResponseOK, NSOpenPanel, NSPasteboard, NSPasteboardTypeString, NSSavePanel,
};
use objc2_foundation::{NSArray, NSString};
use std::path::PathBuf;

pub(super) fn open(backend: &AppKitBackend, title: &str, filter: &str) -> Option<PathBuf> {
    let panel = NSOpenPanel::openPanel(backend.mtm());
    panel.setTitle(Some(&ns_string(title)));
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(false);
    apply_filter(&panel, filter);

    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel
        .URLs()
        .iter()
        .next()
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
}

pub(super) fn save(backend: &AppKitBackend, title: &str, filter: &str) -> Option<PathBuf> {
    let panel = NSSavePanel::savePanel(backend.mtm());
    panel.setTitle(Some(&ns_string(title)));
    apply_filter(&panel, filter);

    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel
        .URL()
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
}

pub(super) fn pick_directory(backend: &AppKitBackend, title: &str) -> Option<PathBuf> {
    let panel = NSOpenPanel::openPanel(backend.mtm());
    panel.setTitle(Some(&ns_string(title)));
    panel.setCanChooseFiles(false);
    panel.setCanChooseDirectories(true);
    panel.setAllowsMultipleSelection(false);
    panel.setCanCreateDirectories(true);

    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel
        .URLs()
        .iter()
        .next()
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
}

pub(super) fn set_clipboard_text(text: &str) {
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();
    // SAFETY: NSPasteboardTypeString is an AppKit-owned immutable constant.
    let data_type = unsafe { NSPasteboardTypeString };
    pasteboard.setString_forType(&ns_string(text), data_type);
}

pub(super) fn get_clipboard_text() -> Option<String> {
    let pasteboard = NSPasteboard::generalPasteboard();
    // SAFETY: NSPasteboardTypeString is an AppKit-owned immutable constant.
    let data_type = unsafe { NSPasteboardTypeString };
    let text = pasteboard.stringForType(data_type)?.to_string();
    (!text.is_empty()).then_some(text)
}

/// Set the panel's extension filter, if `filter` contains any `*.ext` token.
///
/// Accepts the customary Qt syntax ("Images (*.png *.jpg);;Text (*.txt)") as
/// well as bare glob lists. `setAllowedFileTypes:` is deprecated in favour of
/// UTIs, but the UTType binding is not compiled into this build and extensions
/// are exactly what the public API offers.
#[allow(deprecated)]
fn apply_filter(panel: &NSSavePanel, filter: &str) {
    let extensions = parse_extensions(filter);
    if extensions.is_empty() {
        return;
    }
    let strings: Vec<Retained<NSString>> = extensions.iter().map(|ext| ns_string(ext)).collect();
    let array = NSArray::from_retained_slice(&strings);
    panel.setAllowedFileTypes(Some(&array));
}

/// Extract the extensions from `*.ext` tokens. Splits on `;;`, `;` and
/// whitespace; a token that is not `*.name` is ignored. The order is kept and
/// duplicates are dropped, so the save panel's first preferred extension is
/// the first pattern the caller listed.
pub(super) fn parse_extensions(filter: &str) -> Vec<String> {
    let mut extensions: Vec<String> = Vec::new();
    for token in filter.split(|c: char| c == ';' || c.is_whitespace()) {
        let token = token.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '"' | '\''));
        let Some(ext) = token.strip_prefix("*.") else {
            continue;
        };
        if ext.is_empty() || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        if !extensions.iter().any(|known| known == ext) {
            extensions.push(ext.to_string());
        }
    }
    extensions
}

#[cfg(test)]
mod tests {
    use super::parse_extensions;

    #[test]
    fn extracts_qt_style_patterns() {
        assert_eq!(
            parse_extensions("Images (*.png *.jpg);;Text (*.txt)"),
            ["png", "jpg", "txt"]
        );
    }

    #[test]
    fn accepts_bare_globs_and_drops_duplicates() {
        assert_eq!(parse_extensions("*.rs, *.toml *.rs"), ["rs", "toml"]);
    }

    #[test]
    fn ignores_filters_without_a_pattern() {
        assert!(parse_extensions("All files").is_empty());
        assert!(parse_extensions("*. bad").is_empty());
    }
}
