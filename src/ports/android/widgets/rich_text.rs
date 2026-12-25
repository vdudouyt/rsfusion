//! RichTextArea size hints.

use crate::types::QueryKind;

pub(super) fn query(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (240, 100),
        QueryKind::MinSizeHint => (120, 48),
    })
}
