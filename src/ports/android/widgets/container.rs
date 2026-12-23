//! Transparent native FrameLayout containers (flat hierarchy).

use super::super::bridge::HostRuntime;
use crate::types::{PropKind, PropValue};

pub(super) fn apply(
    _host: &HostRuntime,
    _handle: u64,
    _prop: PropKind,
    _value: &PropValue,
) -> bool {
    false
}
