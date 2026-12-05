//! Native font chooser.

use crate::ports::with_services;
use crate::types::Font;

/// Open a native font dialog, seeded with `initial`. Returns `None` when the
/// user cancels.
pub fn pick(initial: Font) -> Option<Font> {
    with_services(|s| s.font_dialog(initial))
}

/// Alias for [`pick`].
pub fn show(initial: Font) -> Option<Font> {
    pick(initial)
}
