//! Widget-scoped keyboard shortcut interception for the Qt5 port.
//!
//! A single application-level event filter sees `QEvent::KeyPress` before the
//! focused widget's own `keyPressEvent` (including `QPlainTextEdit`'s return
//! handling). Only a shortcut attached to the focused widget or one of its
//! native ancestors matches; a match consumes the event and fires
//! `Event::Shortcut(action)` at the target node.

use super::qmini::*;
use super::Qt5Backend;
use crate::shortcut::{Key, Shortcut};
use crate::tree::{EltId, Event};
use std::ffi::c_void;

pub(super) fn sync(backend: &mut Qt5Backend, id: EltId, shortcuts: Vec<Shortcut>) {
    if shortcuts.is_empty() {
        backend.widget_shortcuts.remove(&id);
    } else {
        backend.widget_shortcuts.insert(id, shortcuts);
    }
    ensure_filter(backend);
}

pub(super) fn forget(backend: &mut Qt5Backend, id: EltId) {
    if let Some(&widget) = backend.widgets.get(&id) {
        if let Some(ime) = backend.ime_widget {
            if ime == widget as usize || widgets_related(ime, widget as usize) {
                backend.ime_widget = None;
            }
        }
    }
    backend.widget_shortcuts.remove(&id);
}

fn widgets_related(a: usize, b: usize) -> bool {
    if a == 0 || b == 0 {
        return false;
    }
    if a == b {
        return true;
    }
    // Event receivers outside the target map can be non-widget QObjects (for
    // example windows or helpers); never treat those as QWidget pointers.
    unsafe {
        if rsf_qt_is_widget(a as *const c_void) == 0 || rsf_qt_is_widget(b as *const c_void) == 0 {
            return false;
        }
        QWidget_isAncestorOf(a as *const QWidget, b as *const QWidget)
            || QWidget_isAncestorOf(b as *const QWidget, a as *const QWidget)
    }
}

fn ensure_filter(backend: &mut Qt5Backend) {
    if backend.shortcut_filter.is_some() || backend.app.is_null() {
        return;
    }
    let self_ptr: *mut Qt5Backend = backend;
    let Some(filter) = (unsafe {
        make_event_filter(move |watched, event_type, event| {
            let backend = &mut *self_ptr;
            handle_event(backend, watched, event_type, event)
        })
    }) else {
        return;
    };
    let ptr = filter.as_ptr();
    backend.shortcut_filter = Some(filter);
    unsafe { install_event_filter(backend.app, ptr) };
}

fn handle_event(
    backend: &mut Qt5Backend,
    watched: *mut c_void,
    event_type: u16,
    event: *mut c_void,
) -> bool {
    if event_type == QT_EVENT_INPUTMETHOD {
        let watched_id = watched as usize;
        let preedit = unsafe { event_utf8(event, rsf_qt_input_preedit_utf8) };
        if preedit.is_empty() {
            if let Some(ime) = backend.ime_widget {
                if ime == watched_id || widgets_related(ime, watched_id) {
                    backend.ime_widget = None;
                }
            }
        } else if unsafe { rsf_qt_is_widget(watched) } != 0 {
            backend.ime_widget = Some(watched_id);
        } else {
            let focus = unsafe { QApplication_focusWidget() };
            backend.ime_widget = (!focus.is_null()).then_some(focus as usize);
        }
        return false;
    }
    if event_type == QT_EVENT_FOCUSOUT {
        // Clear only the composition belonging to the widget losing focus (or
        // its parent/child), never an unrelated widget's composition state.
        if let Some(ime) = backend.ime_widget {
            if ime == watched as usize || widgets_related(ime, watched as usize) {
                backend.ime_widget = None;
            }
        }
        return false;
    }
    if event_type != QT_EVENT_KEYPRESS || backend.widget_shortcuts.is_empty() {
        return false;
    }
    let focus = unsafe { QApplication_focusWidget() };
    if focus.is_null() {
        return false;
    }
    if backend
        .ime_widget
        .is_some_and(|ime| ime == focus as usize || widgets_related(ime, focus as usize))
    {
        return false;
    }
    let key_code = unsafe { rsf_qt_key_event_key(event) };
    let Some(key) = qt_key(key_code) else {
        return false;
    };
    let raw_mods = unsafe { rsf_qt_key_event_modifiers(event) };
    let ctrl = raw_mods & 0x0400_0000 != 0;
    let shift = raw_mods & 0x0200_0000 != 0;
    let alt = raw_mods & 0x0800_0000 != 0;
    let meta = raw_mods & 0x1000_0000 != 0;

    let mut chosen: Option<(EltId, String, usize)> = None;
    for (&id, shortcuts) in &backend.widget_shortcuts {
        if shortcuts.is_empty() {
            continue;
        }
        let Some(&widget) = backend.widgets.get(&id) else {
            continue;
        };
        if widget.is_null() {
            continue;
        }
        let owns_focus = widget as *const QWidget == focus as *const QWidget
            || unsafe {
                QWidget_isAncestorOf(widget as *const QWidget, focus as *const QWidget)
            };
        if !owns_focus {
            continue;
        }
        for shortcut in shortcuts {
            let Some(action) = shortcut.action.as_ref() else {
                continue;
            };
            if shortcut.matches_pressed(key, ctrl, shift, alt, meta) {
                let candidate = widget as usize;
                let replace = match chosen {
                    None => true,
                    Some((_, _, best)) => {
                        best != candidate
                            && unsafe {
                                QWidget_isAncestorOf(
                                    best as *mut c_void as *const QWidget,
                                    candidate as *mut c_void as *const QWidget,
                                )
                            }
                    }
                };
                if replace {
                    chosen = Some((id, action.clone(), candidate));
                }
                break;
            }
        }
    }

    if let Some((id, action, _)) = chosen {
        backend.fire_event(id, Event::Shortcut(action));
        true
    } else {
        false
    }
}

fn qt_key(code: i32) -> Option<Key> {
    Some(match code {
        0x0100_0000 => Key::Escape,
        0x0100_0001 | 0x0100_0002 => Key::Tab,
        0x0100_0003 => Key::Backspace,
        0x0100_0004 | 0x0100_0005 => Key::Enter,
        0x0100_0006 => Key::Insert,
        0x0100_0007 => Key::Delete,
        0x0100_0010 => Key::Home,
        0x0100_0011 => Key::End,
        0x0100_0012 => Key::Left,
        0x0100_0013 => Key::Up,
        0x0100_0014 => Key::Right,
        0x0100_0015 => Key::Down,
        0x0100_0016 => Key::PageUp,
        0x0100_0017 => Key::PageDown,
        0x0100_0030 => Key::F1,
        0x0100_0031 => Key::F2,
        0x0100_0032 => Key::F3,
        0x0100_0033 => Key::F4,
        0x0100_0034 => Key::F5,
        0x0100_0035 => Key::F6,
        0x0100_0036 => Key::F7,
        0x0100_0037 => Key::F8,
        0x0100_0038 => Key::F9,
        0x0100_0039 => Key::F10,
        0x0100_003a => Key::F11,
        0x0100_003b => Key::F12,
        0x20..=0x7e => Key::Char(char::from_u32(code as u32)?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{Backend, Services};
    use crate::shortcut::Modifiers;
    use crate::tree::WidgetTree;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn widget_shortcut_enter_consumes_and_shift_enter_inserts_newline() {
        if std::env::var_os("QT_QPA_PLATFORM").is_none() {
            std::env::set_var("QT_QPA_PLATFORM", "offscreen");
        }
        let mut backend = Qt5Backend::new();
        let mut tree = WidgetTree::new();
        let root = tree.add_node(crate::tree::WidgetKind::Window, None);
        let area = tree.add_node(crate::tree::WidgetKind::TextArea, Some(root));
        let other = tree.add_node(crate::tree::WidgetKind::TextArea, Some(root));
        tree.add_widget_shortcut(
            area,
            Shortcut::new(Key::Enter, Modifiers::default(), "send"),
        );
        backend.push_updates(tree.pull_updates());
        backend.show_window();
        unsafe {
            QCoreApplication_processEvents(0);
        }

        let fired = Rc::new(RefCell::new(Vec::new()));
        let fired_for_handler = Rc::clone(&fired);
        backend.set_event_handler(move |_backend, id, event| {
            if let Event::Shortcut(action) = event {
                fired_for_handler.borrow_mut().push((id, action));
            }
        });

        let area_widget = backend.widgets.get(&area).copied().expect("text area widget");
        let other_widget = backend.widgets.get(&other).copied().expect("other widget");
        unsafe {
            QWidget_setFocus(area_widget as *mut QWidget, QT_FOCUS_REASON_OTHER);
            QCoreApplication_processEvents(0);
        }
        assert!(
            unsafe { QApplication_focusWidget() as *mut c_void == area_widget },
            "text area did not take focus"
        );

        // Plain Enter is consumed: action fires and no newline is inserted.
        unsafe {
            rsf_qt_send_key_to_focus(0x0100_0004, 0, '\r' as i32);
        }
        assert_eq!(
            fired.borrow().as_slice(),
            &[(area, "send".to_string())]
        );
        assert_eq!(
            unsafe { plain_text_edit_text(area_widget as *const QPlainTextEdit) },
            ""
        );

        // Shift+Enter is unmatched and must pass through to the editor.
        unsafe {
            rsf_qt_send_key_to_focus(0x0100_0004, 0x0200_0000, '\r' as i32);
        }
        assert_eq!(fired.borrow().len(), 1);
        assert_eq!(
            unsafe { plain_text_edit_text(area_widget as *const QPlainTextEdit) },
            "\n"
        );

        // Keypad Enter shares the same portable key and consumes the shortcut.
        unsafe {
            rsf_qt_send_key_to_focus(0x0100_0005, 0, '\r' as i32);
        }
        assert_eq!(fired.borrow().len(), 2);
        assert_eq!(
            unsafe { plain_text_edit_text(area_widget as *const QPlainTextEdit) },
            "\n"
        );

        // Focus another field: the shortcut must not fire there, and its native
        // Enter handling must remain untouched.
        unsafe {
            QWidget_setFocus(other_widget as *mut QWidget, QT_FOCUS_REASON_OTHER);
            QCoreApplication_processEvents(0);
        }
        assert!(unsafe { QApplication_focusWidget() as *mut c_void == other_widget });
        unsafe {
            rsf_qt_send_key_to_focus(0x0100_0004, 0, '\r' as i32);
        }
        assert_eq!(fired.borrow().len(), 2);
        assert_eq!(
            unsafe { plain_text_edit_text(other_widget as *const QPlainTextEdit) },
            "\n"
        );
        assert_eq!(
            unsafe { plain_text_edit_text(area_widget as *const QPlainTextEdit) },
            "\n"
        );

        // IME preedit on the focused target blocks the shortcut; clearing the
        // preedit restores it. State is tracked by widget identity.
        unsafe {
            QWidget_setFocus(area_widget as *mut QWidget, QT_FOCUS_REASON_OTHER);
            QCoreApplication_processEvents(0);
            rsf_qt_send_preedit_to_focus(b"ka".as_ptr(), 2);
            rsf_qt_send_key_to_focus(0x0100_0004, 0, '\r' as i32);
        }
        assert_eq!(fired.borrow().len(), 2, "composition must suppress submit");
        unsafe {
            rsf_qt_send_preedit_to_focus(std::ptr::null(), 0);
            rsf_qt_send_key_to_focus(0x0100_0004, 0, '\r' as i32);
        }
        assert_eq!(
            fired.borrow().len(),
            3,
            "clearing preedit must re-enable the shortcut"
        );

        // Focus-out clears the composing widget's state as well.
        unsafe {
            rsf_qt_send_preedit_to_focus(b"x".as_ptr(), 1);
            QWidget_setFocus(other_widget as *mut QWidget, QT_FOCUS_REASON_OTHER);
            QCoreApplication_processEvents(0);
            QWidget_setFocus(area_widget as *mut QWidget, QT_FOCUS_REASON_OTHER);
            QCoreApplication_processEvents(0);
            rsf_qt_send_key_to_focus(0x0100_0004, 0, '\r' as i32);
        }
        assert_eq!(
            fired.borrow().len(),
            4,
            "focus-out must clear the old widget's IME composition state"
        );

        // Composition tracked on an unrelated widget must not block the
        // focused target's shortcut.
        backend.ime_widget = Some(other_widget as usize);
        unsafe {
            rsf_qt_send_key_to_focus(0x0100_0004, 0, '\r' as i32);
        }
        assert_eq!(
            fired.borrow().len(),
            5,
            "unrelated IME owner must not block focused target shortcut"
        );
        backend.ime_widget = None;
    }
}
