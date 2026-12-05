//! A native progress dialog.
//!
//! The dialog is shown as soon as it is opened and updates on every
//! [`set_value`](ProgressDialog::set_value). Dropping the handle closes it, so a
//! long operation can simply keep it in scope:
//!
//! ```ignore
//! let mut progress = ProgressDialog::open("Copying", "Copying files…", 0, 100, true);
//! for i in 0..=100 {
//!     progress.set_value(i);
//! }
//! if progress.was_cancelled() { /* … */ }
//! ```

use crate::ports::with_services;

pub struct ProgressDialog {
    id: u64,
    value: i64,
}

impl ProgressDialog {
    /// Open the dialog over the active window. A `cancelable` dialog shows a
    /// Cancel button; [`was_cancelled`](Self::was_cancelled) reports whether it
    /// was pressed.
    pub fn open(title: &str, label: &str, min: i64, max: i64, cancelable: bool) -> Self {
        let id = with_services(|s| s.progress_dialog_open(title, label, min, max, cancelable));
        Self { id, value: min }
    }

    pub fn set_value(&mut self, value: i64) {
        self.value = value;
        with_services(|s| s.progress_dialog_set_value(self.id, value, ""));
    }

    /// Replace the descriptive label while keeping the current value.
    pub fn set_label(&mut self, label: &str) {
        let value = self.value;
        with_services(|s| s.progress_dialog_set_value(self.id, value, label));
    }

    pub fn was_cancelled(&self) -> bool {
        with_services(|s| s.progress_dialog_cancelled(self.id))
    }

    /// Close the dialog. Returns whether the user had cancelled it.
    pub fn close(mut self) -> bool {
        let cancelled = with_services(|s| s.progress_dialog_cancelled(self.id));
        with_services(|s| {
            s.progress_dialog_close(self.id);
        });
        self.id = 0;
        cancelled
    }
}

impl Drop for ProgressDialog {
    fn drop(&mut self) {
        if self.id != 0 {
            with_services(|s| {
                s.progress_dialog_close(self.id);
            });
        }
    }
}
