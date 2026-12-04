use super::super::qmini::*;
use super::super::{Qt5Backend, WindowEntry};
use crate::tree::{EltId, WidgetKind};
use std::ffi::c_void;

pub(super) unsafe fn create(backend: &mut Qt5Backend, id: EltId) {
    if !backend.main_window_registered {
        // Main window — use existing central widget
        backend.main_window_registered = true;
        backend.widgets.insert(id, backend.central);
        backend.kinds.insert(id, WidgetKind::Window);
        // The main window is put on screen by `run_event_loop`.
        backend.window_stack.push(WindowEntry {
            widget: backend.central as *mut QWidget,
            on_screen: false,
        });
        backend.watch_resizes(backend.central);
    } else {
        // Dialog window — a real QDialog, parented to the main window so
        // Qt centers it there. Deliberately NOT shown here: its children
        // are created by later updates in this same stream, and a child
        // added under an already-visible parent stays hidden. `exec_modal`
        // shows it once the tree is fully built.
        let dialog = backend.alloc_child::<QDialog>();
        QDialog_init(dialog, backend.main_window as *mut QWidget, 0);
        QWidget_setWindowModality(dialog as *mut QWidget, 2); // ApplicationModal
        backend.widgets.insert(id, dialog as *mut c_void);
        backend.kinds.insert(id, WidgetKind::Window);
        backend.window_stack.push(WindowEntry {
            widget: dialog as *mut QWidget,
            on_screen: false,
        });
        backend.watch_resizes(dialog as *mut c_void);
    }
}
