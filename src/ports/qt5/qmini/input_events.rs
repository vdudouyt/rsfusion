//! C-ABI helpers for Qt input events (implemented in qt_helpers.cpp).
//!
//! QKeyEvent/QInputMethodEvent accessors are inline in Qt's headers, so they
//! have no exported C++ symbols to declare directly. The helper functions in
//! `qt_helpers.cpp` expose just those inline reads.

use std::ffi::c_void;

extern "C" {
    pub fn rsf_qt_key_event_key(event: *const c_void) -> i32;
    pub fn rsf_qt_key_event_modifiers(event: *const c_void) -> i32;
    pub fn rsf_qt_key_event_autorepeat(event: *const c_void) -> i32;
    pub fn rsf_qt_key_event_text_utf8(event: *const c_void, out: *mut u8, cap: i32) -> i32;

    pub fn rsf_qt_mouse_x(event: *const c_void) -> i32;
    pub fn rsf_qt_mouse_y(event: *const c_void) -> i32;
    pub fn rsf_qt_mouse_button(event: *const c_void) -> i32;
    pub fn rsf_qt_wheel_delta_x(event: *const c_void) -> i32;
    pub fn rsf_qt_wheel_delta_y(event: *const c_void) -> i32;

    pub fn rsf_qt_input_commit_utf8(event: *const c_void, out: *mut u8, cap: i32) -> i32;
    pub fn rsf_qt_input_preedit_utf8(event: *const c_void, out: *mut u8, cap: i32) -> i32;
    pub fn rsf_qt_input_preedit_cursor(event: *const c_void) -> i32;

    /// Test/smoke helper: deliver a real QKeyEvent press+release to the
    /// currently focused widget. `text_char` is a UTF-16 code unit (0 for
    /// non-character keys). Returns 1 if Qt's sendEvent reports delivery.
    pub fn rsf_qt_send_key_to_focus(key: i32, modifiers: i32, text_char: i32) -> i32;

    /// Test/smoke helper: deliver a QInputMethodEvent with `utf8` as preedit
    /// text (empty clears preedit) to the currently focused widget.
    pub fn rsf_qt_send_preedit_to_focus(utf8: *const u8, len: i32) -> i32;
    pub fn rsf_qt_is_widget(obj: *const c_void) -> i32;
}

/// Read a UTF-8 string written by one of the two-call helper functions.
pub unsafe fn event_utf8(
    event: *const c_void,
    f: unsafe extern "C" fn(*const c_void, *mut u8, i32) -> i32,
) -> String {
    let len = f(event, std::ptr::null_mut(), 0);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u8; len as usize];
    f(event, buf.as_mut_ptr(), len);
    String::from_utf8_lossy(&buf).into_owned()
}
