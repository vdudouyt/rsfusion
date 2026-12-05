//! Native colour chooser.
//!
//! ```ignore
//! if let Some(color) = widgetlab::colordialog::pick(widgetlab::types::Color::Inherit) {
//!     // …
//! }
//! ```

use crate::ports::with_services;
use crate::types::Color;

/// Open a native colour dialog, seeded with `initial`. Returns `None` when the
/// user cancels.
pub fn pick(initial: Color) -> Option<Color> {
    with_services(|s| s.color_dialog(initial))
}

/// Alias for [`pick`], matching the verb used by the other dialog modules.
pub fn show(initial: Color) -> Option<Color> {
    pick(initial)
}
