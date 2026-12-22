//! Menu bar on iOS: documented no-op.
//!
//! UIKit has no application menu bar. Rather than inventing a fake window or
//! stealing screen space, the declaration is accepted and ignored. Context
//! menus still use a native action sheet (`dialogs::show_context_menu`).

use super::super::IosBackend;
use crate::menu::MenuBarEntry;
use crate::tree::EltId;

pub(crate) fn install(_backend: &mut IosBackend, _root: EltId, _entries: &[MenuBarEntry]) {}
