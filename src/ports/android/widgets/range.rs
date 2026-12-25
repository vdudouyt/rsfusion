//! Range widget size hints.

use crate::types::QueryKind;

pub(super) fn query_progress(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (100, 20),
        QueryKind::MinSizeHint => (40, 20),
    })
}

pub(super) fn query_slider(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (150, 48),
        QueryKind::MinSizeHint => (40, 48),
    })
}

pub(super) fn query_spin(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (180, 48),
        QueryKind::MinSizeHint => (150, 48),
    })
}

pub(super) fn query_double_spin(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (180, 48),
        QueryKind::MinSizeHint => (150, 48),
    })
}
