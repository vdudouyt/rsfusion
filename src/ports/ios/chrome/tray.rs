//! Tray icon on iOS: documented no-op.
//!
//! iOS has no system tray or status-bar item API for apps. The declaration is
//! accepted without creating any native object.

use super::super::IosBackend;
use crate::tray::TrayIconConfig;
use crate::tree::EltId;

pub(crate) fn install(_backend: &mut IosBackend, _root: EltId, _config: &TrayIconConfig) {}
