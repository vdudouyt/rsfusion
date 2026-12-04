use std::panic::{self, AssertUnwindSafe};

pub fn catch_handler<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|e| {
        if let Some(s) = e.downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = e.downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_string()
        }
    })
}

/// Run `f`, catching any panic so it cannot unwind across the FFI boundary back
/// into Qt (which would abort the process). Returns `Some(f())` normally, or
/// `None` if `f` panicked — the panic message is written to stderr so it is not
/// lost. Every native signal slot is wrapped in this at the innermost Rust frame
/// before control returns to Qt.
pub fn guard<R>(f: impl FnOnce() -> R) -> Option<R> {
    match catch_handler(f) {
        Ok(value) => Some(value),
        Err(msg) => {
            eprintln!("[widgetlab] panic caught in native callback: {msg}");
            None
        }
    }
}
