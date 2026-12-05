//! `QInputDialog` helpers: text, integer, floating point and item choice.
//!
//! The text/int/double cases use Qt's static convenience functions. The item
//! case needs a `QStringList`, so it drives a `QInputDialog` instance instead
//! of relying on the `getItem` overload.

use super::super::qmini::*;
use super::super::Qt5Backend;
use std::mem::MaybeUninit;
use std::os::raw::c_int;

/// The parent for a modal dialog: the innermost open window, else the main one.
fn parent(backend: &Qt5Backend) -> *mut QWidget {
    match backend.window_stack.last() {
        Some(entry) => entry.widget as *mut QWidget,
        None => backend.main_window as *mut QWidget,
    }
}

/// Squeeze an `i64` into the `int` that `QInputDialog`'s numeric modes use.
fn to_int(value: i64) -> c_int {
    value.clamp(i32::MIN as i64, i32::MAX as i64) as c_int
}

pub(super) fn text(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    let parent = parent(backend);
    let title_q = QString::from_str(title);
    let label_q = QString::from_str(label);
    let initial_q = QString::from_str(initial);
    let echo_mode: c_int = if password { 2 } else { 0 };
    let mut ok: u8 = 0;
    let mut ret = MaybeUninit::<QString>::uninit();

    unsafe {
        QInputDialog_getText(
            ret.as_mut_ptr(),
            parent,
            &title_q,
            &label_q,
            echo_mode,
            &initial_q,
            &mut ok,
            0,
            0,
        );
        // `getText` writes a (possibly null) QString into `ret` either way.
        let ret = ret.assume_init();
        if ok == 0 {
            drop(ret);
            return None;
        }
        let text = ret.to_string_lossy();
        drop(ret);
        Some(text)
    }
}

pub(super) fn int(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    let parent = parent(backend);
    let title_q = QString::from_str(title);
    let label_q = QString::from_str(label);
    let mut ok: u8 = 0;

    let value = unsafe {
        QInputDialog_getInt(
            parent,
            &title_q,
            &label_q,
            to_int(initial),
            to_int(min),
            to_int(max),
            to_int(step),
            &mut ok,
            0,
        )
    };

    if ok == 0 {
        None
    } else {
        Some(value as i64)
    }
}

pub(super) fn double(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    let parent = parent(backend);
    let title_q = QString::from_str(title);
    let label_q = QString::from_str(label);
    let mut ok: u8 = 0;

    let value = unsafe {
        QInputDialog_getDouble(
            parent, &title_q, &label_q, initial, min, max, decimals, &mut ok, 0, 1.0,
        )
    };

    if ok == 0 {
        None
    } else {
        Some(value)
    }
}

pub(super) fn item(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    let parent = parent(backend);
    let title_q = QString::from_str(title);
    let label_q = QString::from_str(label);
    let current_text = items.get(current).map_or("", String::as_str);
    let current_q = QString::from_str(current_text);

    let mut list = QStringList::with_capacity(items.len());
    for item in items {
        list.push(QString::from_str(item));
    }

    unsafe {
        let dialog = backend.alloc_child::<QInputDialog>();
        QInputDialog_init(dialog, parent, 0);
        QWidget_setWindowTitle(dialog as *mut QWidget, &title_q);
        QInputDialog_setLabelText(dialog, &label_q);
        // Same order as Qt's own `getItem`: items, current text, then
        // editability, so the combo box is the active input widget.
        QInputDialog_setComboBoxItems(dialog, &list);
        QInputDialog_setTextValue(dialog, &current_q);
        QInputDialog_setComboBoxEditable(dialog, editable);

        let accepted = QDialog_exec(dialog as *mut QDialog);
        let chosen = if accepted != 0 {
            let mut value = MaybeUninit::<QString>::uninit();
            QInputDialog_textValue(value.as_mut_ptr(), dialog);
            let value = value.assume_init();
            let text = value.to_string_lossy();
            drop(value);
            Some(text)
        } else {
            None
        };
        QObject_deleteLater(dialog as *mut QWidget);

        let chosen = chosen?;
        match items.iter().position(|item| item == &chosen) {
            Some(index) => Some(index),
            None if editable => Some(current),
            None => None,
        }
    }
}
