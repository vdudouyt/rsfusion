//! Window nodes. The main window and its root content view are created with
//! the backend; this only registers the tree node against them. Extra Window
//! nodes currently create a hidden dialog window stub in the backend.

use super::super::IosBackend;
use crate::tree::EltId;

pub(super) fn create(backend: &mut IosBackend, id: EltId) {
    backend.create_window(id);
}
