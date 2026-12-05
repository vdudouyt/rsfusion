//! Window nodes. The main window already exists by the time the tree is
//! mounted (the runner asks for `window_handle()` before the first update), so
//! this only binds the node to it. Later `Window` nodes are dialog windows and
//! are shown by `exec_modal`.

use super::super::AppKitBackend;
use crate::tree::EltId;

pub(super) fn create(backend: &mut AppKitBackend, id: EltId) {
    backend.create_window(id);
}
