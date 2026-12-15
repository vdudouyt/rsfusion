use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::input::{InputEvent, InputModifiers, KeyEvent, MouseButton};
use crate::shortcut::Key;
use crate::tree::{EltId, Event};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

/// QWidget's vtable is copied once and its event slots are redirected to one
/// Rust trampoline. Qt then calls us inside the real paint/key/input-method
/// events, which is the only place a QPainter may be started on a widget.
static EVENT_VTABLE: OnceLock<usize> = OnceLock::new();

/// Maps a live native QWidget back to the backend element whose canvas it shows.
static EVENT_WIDGETS: OnceLock<Mutex<HashMap<usize, (usize, EltId)>>> = OnceLock::new();

const VTABLE_SLOTS: usize = 128;

fn event_widgets() -> &'static Mutex<HashMap<usize, (usize, EltId)>> {
    EVENT_WIDGETS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    // A plain QWidget is the paint surface and the native input recipient. Its
    // event handlers are replaced with Rust trampolines so keys, IME and mouse
    // input arrive through Qt's own event pipeline.
    let w = backend.alloc_child::<QWidget>();
    QWidget_init(w, native_parent, 0);
    QWidget_setFocusPolicy(w, QT_STRONG_FOCUS);
    QWidget_setAttribute(w, QT_WA_INPUT_METHOD_ENABLED, true);
    install_event_vtable(w);
    event_widgets()
        .lock()
        .expect("self-drawn widget registry poisoned")
        .insert(w as usize, (backend as *mut Qt5Backend as usize, id));
    QWidget_setFocus(w, QT_FOCUS_REASON_OTHER);
    w as *mut c_void
}

/// The backend is going away; drop every widget registration in one go.
pub(super) fn clear() {
    if let Some(registry) = EVENT_WIDGETS.get() {
        if let Ok(mut widgets) = registry.lock() {
            widgets.clear();
        }
    }
}

/// The widget is about to be deleted; its event trampoline must not find a
/// stale backend/element pair if Qt delivers anything while deletion is queued.
pub(super) fn forget(widget: *mut c_void) {
    if let Some(registry) = EVENT_WIDGETS.get() {
        if let Ok(mut widgets) = registry.lock() {
            widgets.remove(&(widget as usize));
        }
    }
}

unsafe fn install_event_vtable(widget: *mut QWidget) {
    if let Some(&vtable) = EVENT_VTABLE.get() {
        *(widget as *mut *const usize) = vtable as *const usize;
        return;
    }

    let vptr = *(widget as *const *const usize);
    if vptr.is_null() {
        return;
    }

    // The base QWidget implementations we replace. Several default handlers
    // (paintEvent, mouseMoveEvent, mouseReleaseEvent, inputMethodEvent,
    // wheelEvent) share one folded no-op address, so match against the whole
    // set rather than a single paint marker.
    let handlers = [
        QWidget_paintEvent as *const () as usize,
        QWidget_keyPressEvent as *const () as usize,
        QWidget_mousePressEvent as *const () as usize,
        QWidget_mouseReleaseEvent as *const () as usize,
        QWidget_mouseMoveEvent as *const () as usize,
        QWidget_inputMethodEvent as *const () as usize,
        QWidget_wheelEvent as *const () as usize,
        QWidget_focusInEvent as *const () as usize,
        QWidget_focusOutEvent as *const () as usize,
    ];
    let mut slots: Vec<usize> = (0..VTABLE_SLOTS).map(|i| *vptr.add(i)).collect();

    let mut replaced = false;
    for slot in &mut slots {
        if handlers.contains(slot) {
            *slot = rust_widget_event as *const () as usize;
            replaced = true;
        }
    }
    if !replaced {
        return;
    }

    // One copy of the vtable serves every self-drawn widget for the process;
    // Qt only reads it and each object keeps its own state.
    let vtable = Box::leak(slots.into_boxed_slice()).as_mut_ptr();
    let _ = EVENT_VTABLE.set(vtable as usize);
    *(widget as *mut *const usize) = vtable as *const usize;
}

fn target_of(widget: *mut QWidget) -> Option<(usize, EltId)> {
    event_widgets()
        .lock()
        .ok()
        .and_then(|widgets| widgets.get(&(widget as usize)).copied())
}

unsafe extern "C" fn rust_widget_event(widget: *mut QWidget, event: *mut c_void) {
    if event.is_null() {
        return;
    }
    let Some((backend, id)) = target_of(widget) else {
        return;
    };
    let event_type = *((event as *const u8).add(OFFSET_QEVENT_T) as *const u16);
    crate::panic_guard::guard(|| {
        let backend = &mut *(backend as *mut Qt5Backend);
        match event_type {
            QT_EVENT_PAINT => {
                backend.paint_self_drawn(id, widget as *mut c_void);
            }
            QT_EVENT_KEYPRESS => {
                if let Some(input) = decode_key_event(event) {
                    backend.fire_event(id, Event::Input(input));
                }
            }
            QT_EVENT_INPUTMETHOD => {
                let commit = event_utf8(event, rsf_qt_input_commit_utf8);
                let preedit = event_utf8(event, rsf_qt_input_preedit_utf8);
                let cursor = rsf_qt_input_preedit_cursor(event);
                if !commit.is_empty() {
                    backend.fire_event(id, Event::Input(InputEvent::Text(commit)));
                }
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Preedit {
                        text: preedit,
                        cursor: (cursor >= 0).then_some(cursor as usize),
                    }),
                );
            }
            QT_EVENT_MOUSEBUTTONPRESS | 4 /* MouseButtonDblClick */ => {
                QWidget_setFocus(widget, QT_FOCUS_REASON_MOUSE);
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::MouseDown {
                        x: rsf_qt_mouse_x(event),
                        y: rsf_qt_mouse_y(event),
                        button: mouse_button(rsf_qt_mouse_button(event)),
                    }),
                );
            }
            QT_EVENT_MOUSEBUTTONRELEASE => {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::MouseUp {
                        x: rsf_qt_mouse_x(event),
                        y: rsf_qt_mouse_y(event),
                        button: mouse_button(rsf_qt_mouse_button(event)),
                    }),
                );
            }
            QT_EVENT_MOUSEMOVE => {
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::MouseMove {
                        x: rsf_qt_mouse_x(event),
                        y: rsf_qt_mouse_y(event),
                    }),
                );
            }
            QT_EVENT_ENTER => {
                backend.fire_event(id, Event::Input(InputEvent::MouseEnter));
            }
            QT_EVENT_LEAVE => {
                backend.fire_event(id, Event::Input(InputEvent::MouseLeave));
            }
            QT_EVENT_WHEEL => {
                let dy = rsf_qt_wheel_delta_y(event);
                let dx = rsf_qt_wheel_delta_x(event);
                backend.fire_event(
                    id,
                    Event::Input(InputEvent::Wheel {
                        x: rsf_qt_mouse_x(event),
                        y: rsf_qt_mouse_y(event),
                        delta_x: wheel_steps(dx),
                        delta_y: wheel_steps(dy),
                    }),
                );
            }
            QT_EVENT_FOCUSIN => {
                backend.fire_event(id, Event::Input(InputEvent::Focus(true)));
            }
            QT_EVENT_FOCUSOUT => {
                backend.fire_event(id, Event::Input(InputEvent::Focus(false)));
            }
            _ => {}
        }
    });
}

fn wheel_steps(delta: i32) -> i32 {
    if delta == 0 {
        0
    } else if delta.abs() >= 120 {
        delta / 120
    } else if delta > 0 {
        1
    } else {
        -1
    }
}

fn mouse_button(button: i32) -> MouseButton {
    match button & 0x0f {
        1 => MouseButton::Left,
        2 => MouseButton::Right,
        4 => MouseButton::Middle,
        _ => MouseButton::Other,
    }
}

unsafe fn decode_key_event(event: *mut c_void) -> Option<InputEvent> {
    let key_code = rsf_qt_key_event_key(event);
    let raw_mods = rsf_qt_key_event_modifiers(event);
    let modifiers = InputModifiers {
        ctrl: raw_mods & 0x0400_0000 != 0,
        shift: raw_mods & 0x0200_0000 != 0,
        alt: raw_mods & 0x0800_0000 != 0,
        meta: raw_mods & 0x1000_0000 != 0,
    };
    let repeat = rsf_qt_key_event_autorepeat(event) != 0;
    let text = event_utf8(event, rsf_qt_key_event_text_utf8);

    let named = match key_code {
        0x0100_0000 => Some(Key::Escape),
        0x0100_0001 => Some(Key::Tab),
        0x0100_0002 => Some(Key::Tab), // Backtab
        0x0100_0003 => Some(Key::Backspace),
        0x0100_0004 | 0x0100_0005 => Some(Key::Enter),
        0x0100_0006 => Some(Key::Insert),
        0x0100_0007 => Some(Key::Delete),
        0x0100_0010 => Some(Key::Home),
        0x0100_0011 => Some(Key::End),
        0x0100_0012 => Some(Key::Left),
        0x0100_0013 => Some(Key::Up),
        0x0100_0014 => Some(Key::Right),
        0x0100_0015 => Some(Key::Down),
        0x0100_0016 => Some(Key::PageUp),
        0x0100_0017 => Some(Key::PageDown),
        0x0100_0030 => Some(Key::F1),
        0x0100_0031 => Some(Key::F2),
        0x0100_0032 => Some(Key::F3),
        0x0100_0033 => Some(Key::F4),
        0x0100_0034 => Some(Key::F5),
        0x0100_0035 => Some(Key::F6),
        0x0100_0036 => Some(Key::F7),
        0x0100_0037 => Some(Key::F8),
        0x0100_0038 => Some(Key::F9),
        0x0100_0039 => Some(Key::F10),
        0x0100_003a => Some(Key::F11),
        0x0100_003b => Some(Key::F12),
        _ => None,
    };
    if let Some(key) = named {
        return Some(InputEvent::Key(KeyEvent {
            key,
            modifiers,
            text: String::new(),
            repeat,
        }));
    }

    // Text produced by the active layout (including dead-key composition and
    // AltGr) is used as-is. Ctrl/Command chords are commands rather than text;
    // their QKeyEvent::text() is a control character or empty.
    let printable: String = text.chars().filter(|c| !c.is_control()).collect();
    let command_chord = modifiers.meta || (modifiers.ctrl && !modifiers.alt);
    if !command_chord && !printable.is_empty() {
        if let Some(ch) = printable.chars().next() {
            return Some(InputEvent::Key(KeyEvent {
                key: Key::Char(ch),
                modifiers,
                text: printable,
                repeat,
            }));
        }
    }

    if command_chord {
        // Use the layout's logical key for ASCII letters/numbers; Qt's key()
        // is layout-aware.
        if (0x20..=0x7e).contains(&key_code) {
            let mut ch = char::from_u32(key_code as u32)?;
            if ch.is_ascii_uppercase() {
                ch = ch.to_ascii_lowercase();
            }
            return Some(InputEvent::Key(KeyEvent {
                key: Key::Char(ch),
                modifiers,
                text: String::new(),
                repeat,
            }));
        }
        // Some layouts map punctuation to non-ASCII key codes; fall back to the
        // produced text when there is one.
        if let Some(ch) = text.chars().next() {
            return Some(InputEvent::Key(KeyEvent {
                key: Key::Char(ch),
                modifiers,
                text: String::new(),
                repeat,
            }));
        }
        return None;
    }

    None
}
