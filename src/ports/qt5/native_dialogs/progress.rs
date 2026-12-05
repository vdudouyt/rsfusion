//! `QProgressDialog` handle table.
//!
//! The public API only ever sees a `u64`, so each live dialog is kept in a
//! thread-local table. Everything here runs on the UI thread, and the table is
//! only borrowed around the Qt calls themselves — never across
//! `processEvents()`, which may re-enter `set_value`/`close` from a callback.

use super::super::qmini::*;
use super::super::Qt5Backend;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::raw::c_int;

thread_local! {
    /// Open dialogs, keyed by the handle handed to the public API.
    static DIALOGS: RefCell<HashMap<u64, *mut QProgressDialog>> =
        RefCell::new(HashMap::new());
    /// Handle counter; 0 is reserved (the public API treats it as "closed").
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

/// Squeeze an `i64` into the `int` that Qt's progress range is expressed in.
fn to_int(value: i64) -> c_int {
    value.clamp(i32::MIN as i64, i32::MAX as i64) as c_int
}

pub(super) fn open(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    let title_q = QString::from_str(title);
    let label_q = QString::from_str(label);
    let cancel_q = QString::from_str(if cancelable { "Cancel" } else { "" });

    unsafe {
        // Parent the dialog to the innermost open window, so it is centered
        // there and nested dialogs unwind in order.
        let parent = match backend.window_stack.last() {
            Some(entry) => entry.widget,
            None => backend.main_window as *mut QWidget,
        };

        let dialog = backend.alloc_child::<QProgressDialog>();
        QProgressDialog_init(
            dialog,
            &label_q,
            &cancel_q,
            to_int(min),
            to_int(max),
            parent,
            0,
        );
        QWidget_setWindowTitle(dialog as *mut QWidget, &title_q);
        QWidget_setWindowModality(dialog as *mut QWidget, 1); // WindowModal
        QProgressDialog_setMinimumDuration(dialog, 0);
        QProgressDialog_setAutoClose(dialog, false);
        QProgressDialog_setAutoReset(dialog, false);
        QProgressDialog_setValue(dialog, to_int(min));
        if !cancelable {
            QProgressDialog_setCancelButton(dialog, std::ptr::null_mut());
        }
        QWidget_show(dialog as *mut QWidget);
        QWidget_raise(dialog as *mut QWidget);

        let id = NEXT_ID.with(|next| {
            let id = next.get();
            next.set(id.wrapping_add(1).max(1));
            id
        });
        DIALOGS.with(|dialogs| {
            dialogs.borrow_mut().insert(id, dialog);
        });
        id
    }
}

pub(super) fn set_value(_backend: &mut Qt5Backend, id: u64, value: i64, label: &str) {
    // Release the table borrow before talking to Qt: `processEvents` below can
    // deliver a click that closes the dialog.
    let dialog = DIALOGS.with(|dialogs| dialogs.borrow().get(&id).copied());
    let Some(dialog) = dialog else {
        return;
    };

    unsafe {
        let min = QProgressDialog_minimum(dialog) as i64;
        let max = QProgressDialog_maximum(dialog) as i64;
        let value = if min <= max {
            value.clamp(min, max)
        } else {
            value
        };
        QProgressDialog_setValue(dialog, to_int(value));

        if !label.is_empty() {
            let label_q = QString::from_str(label);
            QProgressDialog_setLabelText(dialog, &label_q);
        }

        // Repaint the dialog (and let the Cancel button react) before the
        // caller goes back to work.
        QCoreApplication_processEvents(0);
    }
}

pub(super) fn cancelled(_backend: &Qt5Backend, id: u64) -> bool {
    DIALOGS.with(|dialogs| {
        let dialogs = dialogs.borrow();
        match dialogs.get(&id) {
            Some(&dialog) => unsafe { QProgressDialog_wasCanceled(dialog) },
            None => false,
        }
    })
}

pub(super) fn close(_backend: &mut Qt5Backend, id: u64) -> bool {
    DIALOGS.with(|dialogs| {
        let mut dialogs = dialogs.borrow_mut();
        let Some(&dialog) = dialogs.get(&id) else {
            return false;
        };

        unsafe {
            let cancelled = QProgressDialog_wasCanceled(dialog);
            QWidget_hide(dialog as *mut QWidget);
            // The dialog is parented, so `deleteLater` is safe here; Qt removes
            // it from the parent when the deletion is delivered.
            QObject_deleteLater(dialog as *mut QWidget);
            dialogs.remove(&id);
            cancelled
        }
    })
}
