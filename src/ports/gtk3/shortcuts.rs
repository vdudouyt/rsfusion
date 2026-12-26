//! Keyboard shortcut interception for the GTK3 port.
//!
//! Each top-level window owns a `GtkEventControllerKey` in the capture phase,
//! so a matching shortcut is consumed before the focused widget (a
//! `GtkTextView`, `GtkEntry`, ...) sees the key. Capture ordering is:
//! widget-scoped shortcuts on the focused ancestor chain, then shortcuts
//! installed for this window, then modal-dialog Escape/default-Enter handling.

use super::ffi::*;
use super::Gtk3Backend;
use crate::shortcut::{target_precedes, Key, Shortcut};
use crate::tree::{EltId, Event};
use std::ffi::c_void;
use std::os::raw::{c_char, c_int, c_uint};

// GDK modifier masks (kept numeric so the FFI surface stays small).
const GDK_SHIFT_MASK: u32 = 1 << 0;
const GDK_CONTROL_MASK: u32 = 1 << 2;
const GDK_MOD1_MASK: u32 = 1 << 3;
const GDK_MOD4_MASK: u32 = 1 << 6;
const GDK_SUPER_MASK: u32 = 1 << 26;
const GDK_HYPER_MASK: u32 = 1 << 27;
const GDK_META_MASK: u32 = 1 << 28;

/// Mod4/Super/Hyper/Meta are all treated as the non-portable `meta` modifier
/// for both shortcut matching and self-drawn KeyEvent modifiers.
pub(super) fn meta_pressed(state: u32) -> bool {
    state & (GDK_MOD4_MASK | GDK_SUPER_MASK | GDK_HYPER_MASK | GDK_META_MASK) != 0
}

struct KeyCtx {
    backend: *mut Gtk3Backend,
    window: *mut GtkWidget,
}

unsafe extern "C" fn drop_key_ctx(data: *mut c_void, _closure: *mut c_void) {
    crate::panic_guard::guard(|| {
        if !data.is_null() {
            drop(Box::from_raw(data as *mut KeyCtx));
        }
    });
}

pub(super) unsafe fn attach_window_controller(
    backend: *mut Gtk3Backend,
    window: *mut GtkWidget,
) {
    if window.is_null() {
        return;
    }
    let controller = gtk_event_controller_key_new(window);
    if controller.is_null() {
        return;
    }
    gtk_event_controller_set_propagation_phase(controller, GTK_PHASE_CAPTURE);
    let ctx = Box::into_raw(Box::new(KeyCtx { backend, window }));
    let cb: GCallback = std::mem::transmute::<
        unsafe extern "C" fn(*mut c_void, c_uint, c_uint, c_uint, *mut c_void) -> c_int,
        GCallback,
    >(on_key_pressed);
    g_signal_connect_data(
        controller,
        b"key-pressed\0".as_ptr() as *const c_char,
        cb,
        ctx as *mut c_void,
        Some(drop_key_ctx),
        G_CONNECT_DEFAULT,
    );
}

unsafe extern "C" fn on_key_pressed(
    _controller: *mut c_void,
    keyval: c_uint,
    _keycode: c_uint,
    state: c_uint,
    data: *mut c_void,
) -> c_int {
    crate::panic_guard::guard(|| -> c_int {
        if data.is_null() {
            return 0;
        }
        let ctx = &*(data as *const KeyCtx);
        if ctx.backend.is_null() {
            return 0;
        }
        let backend = &mut *ctx.backend;
        if backend.dropping {
            return 0;
        }
        if backend.handle_key_event(ctx.window, keyval as u32, state as u32) {
            1
        } else {
            0
        }
    })
    .unwrap_or(0)
}

pub(super) fn decode_keyval(keyval: u32) -> Option<Key> {
    Some(match keyval {
        0xff1b => Key::Escape,
        0xff09 | 0xfe20 => Key::Tab,
        0xff08 => Key::Backspace,
        0xff0d | 0xff8d => Key::Enter,
        0xff63 => Key::Insert,
        0xffff => Key::Delete,
        0xff50 => Key::Home,
        0xff57 => Key::End,
        0xff55 => Key::PageUp,
        0xff56 => Key::PageDown,
        0xff51 => Key::Left,
        0xff52 => Key::Up,
        0xff53 => Key::Right,
        0xff54 => Key::Down,
        0xffbe => Key::F1,
        0xffbf => Key::F2,
        0xffc0 => Key::F3,
        0xffc1 => Key::F4,
        0xffc2 => Key::F5,
        0xffc3 => Key::F6,
        0xffc4 => Key::F7,
        0xffc5 => Key::F8,
        0xffc6 => Key::F9,
        0xffc7 => Key::F10,
        0xffc8 => Key::F11,
        0xffc9 => Key::F12,
        _ => {
            let c = char::from_u32(keyval)?;
            if c.is_control() {
                return None;
            }
            Key::Char(c)
        }
    })
}

pub(super) fn parse_accelerator(text: &str) -> Option<(u32, u32)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut parts: Vec<&str> = text.split('+').collect();
    let key_text = if parts.len() > 1 && parts.last() == Some(&"") {
        parts.pop();
        parts.pop();
        "+"
    } else {
        parts.pop()?
    };
    let key_text = key_text.trim();
    if key_text.is_empty() {
        return None;
    }
    let key = if key_text == "Space" {
        Key::Char(' ')
    } else if key_text == "Plus" {
        Key::Char('+')
    } else {
        Key::parse(key_text)?
    };

    let mut mods = 0u32;
    for part in parts {
        match part.trim() {
            "Ctrl" | "Control" => mods |= GDK_CONTROL_MASK,
            "Shift" => mods |= GDK_SHIFT_MASK,
            "Alt" | "Option" => mods |= GDK_MOD1_MASK,
            "Meta" => mods |= GDK_META_MASK,
            "Hyper" => mods |= GDK_HYPER_MASK,
            "Super" | "Cmd" | "Command" | "Mod4" => mods |= GDK_SUPER_MASK | GDK_MOD4_MASK,
            _ => {}
        }
    }

    let keyval: u32 = match key {
        Key::Char(c) => {
            if c.is_ascii_alphabetic() {
                c.to_ascii_lowercase() as u32
            } else {
                c as u32
            }
        }
        Key::Delete => 0xffff,
        Key::Escape => 0xff1b,
        Key::Enter => 0xff0d,
        Key::Tab => 0xff09,
        Key::Backspace => 0xff08,
        Key::Insert => 0xff63,
        Key::Home => 0xff50,
        Key::End => 0xff57,
        Key::PageUp => 0xff55,
        Key::PageDown => 0xff56,
        Key::Left => 0xff51,
        Key::Right => 0xff53,
        Key::Up => 0xff52,
        Key::Down => 0xff54,
        Key::F1 => 0xffbe,
        Key::F2 => 0xffbf,
        Key::F3 => 0xffc0,
        Key::F4 => 0xffc1,
        Key::F5 => 0xffc2,
        Key::F6 => 0xffc3,
        Key::F7 => 0xffc4,
        Key::F8 => 0xffc5,
        Key::F9 => 0xffc6,
        Key::F10 => 0xffc7,
        Key::F11 => 0xffc8,
        Key::F12 => 0xffc9,
    };
    Some((keyval, mods))
}

unsafe fn is_ancestor(ancestor: *mut GtkWidget, widget: *mut GtkWidget) -> bool {
    if ancestor.is_null() || widget.is_null() {
        return false;
    }
    let mut cur = widget;
    while !cur.is_null() {
        if cur == ancestor {
            return true;
        }
        cur = gtk_widget_get_parent(cur);
    }
    false
}

impl Gtk3Backend {
    /// Whether the focused widget is in an active composition. Self-drawn
    /// preedit state is scoped to the focused self-drawn widget rather than
    /// scanning every context in the window. GTK3 exposes no public preedit
    /// query on native GtkEntry/GtkTextView, so for native editable controls
    /// the caller uses the focused-editable best-effort suppression in
    /// `handle_key_event`.
    pub(super) fn is_composing(&self, focus: *mut GtkWidget) -> bool {
        if focus.is_null() {
            return false;
        }
        let focused_id = self
            .widgets
            .iter()
            .find(|(id, &widget)| {
                widget == focus
                    && (self.self_drawn_preedit.contains_key(id)
                        || self.im_contexts.contains_key(id))
            })
            .map(|(&id, _)| id);
        let Some(id) = focused_id else {
            return false;
        };
        if self
            .self_drawn_preedit
            .get(&id)
            .map_or(false, |s| !s.is_empty())
        {
            return true;
        }
        if let Some(&im) = self.im_contexts.get(&id) {
            if !im.is_null() {
                unsafe {
                    let mut cursor = -1i32;
                    let ptr = rsf_gtk_im_context_get_preedit(im, &mut cursor);
                    if !ptr.is_null() {
                        let nonempty = *ptr != 0;
                        g_free(ptr as *mut c_void);
                        if nonempty {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub(super) fn install_window_shortcuts(
        &mut self,
        root: EltId,
        shortcuts: &[Shortcut],
    ) {
        let window = self
            .window_stack
            .last()
            .map(|e| e.window as usize)
            .unwrap_or(self.main_window as usize);
        let sets = self.window_shortcuts.entry(window).or_default();
        sets.retain(|(existing_root, _)| *existing_root != root);
        if !shortcuts.is_empty() {
            sets.push((root, shortcuts.to_vec()));
        }
        if sets.is_empty() {
            self.window_shortcuts.remove(&window);
        }
    }

    pub(super) fn store_widget_shortcut_list(
        &mut self,
        id: EltId,
        shortcuts: Vec<Shortcut>,
    ) {
        if shortcuts.is_empty() {
            self.widget_shortcuts.remove(&id);
        } else {
            self.widget_shortcuts.insert(id, shortcuts);
        }
    }

    pub(super) fn handle_key_event(
        &mut self,
        window: *mut GtkWidget,
        keyval: u32,
        state: u32,
    ) -> bool {
        let Some(key) = decode_keyval(keyval) else {
            return false;
        };
        let ctrl = state & GDK_CONTROL_MASK != 0;
        let shift = state & GDK_SHIFT_MASK != 0;
        let alt = state & GDK_MOD1_MASK != 0;
        let meta = meta_pressed(state);

        let focus = if !window.is_null() {
            unsafe { gtk_window_get_focus(window) }
        } else {
            std::ptr::null_mut()
        };

        // Marked/composing input owns the keyboard.
        if self.is_composing(focus) {
            return false;
        }

        // GTK3 has no public API for the native entry/text-view IM preedit
        // string. Best-effort mitigation: never steal plain printable
        // characters (and unmodified Enter/Escape window shortcuts) while an
        // editable native control has focus, so typing and IME candidates win.
        let editable_focus = !focus.is_null()
            && unsafe { rsf_gtk_widget_is_editable_text(focus) != 0 };
        let plain_char = matches!(key, Key::Char(_)) && !ctrl && !alt && !meta;
        if editable_focus && plain_char {
            return false;
        }
        let suppress_plain_window_key = editable_focus
            && !ctrl
            && !alt
            && !meta
            && matches!(key, Key::Enter | Key::Escape);

        // 1. Widget-scoped shortcuts on the focused widget's ancestor chain.
        if !self.widget_shortcuts.is_empty() {
            if !focus.is_null() {
                let mut chosen: Option<(EltId, String, *mut GtkWidget, bool)> = None;
                for (&id, shortcuts) in &self.widget_shortcuts {
                    if shortcuts.is_empty() {
                        continue;
                    }
                    let Some(&target) = self.widgets.get(&id) else {
                        continue;
                    };
                    if target.is_null() || unsafe { !is_ancestor(target, focus) } {
                        continue;
                    }
                    let exact = target == focus;
                    for shortcut in shortcuts {
                        let Some(action) = shortcut.action.as_ref() else {
                            continue;
                        };
                        if !shortcut.matches_pressed(key, ctrl, shift, alt, meta) {
                            continue;
                        }
                        let replace = match chosen {
                            None => true,
                            Some((_, _, best_target, best_exact)) => {
                                let candidate_below_best =
                                    unsafe { is_ancestor(best_target, target) };
                                let best_below_candidate =
                                    unsafe { is_ancestor(target, best_target) };
                                target_precedes(
                                    exact,
                                    best_exact,
                                    candidate_below_best,
                                    best_below_candidate,
                                )
                            }
                        };
                        if replace {
                            chosen = Some((id, action.clone(), target, exact));
                        }
                        break;
                    }
                }
                if let Some((id, action, _, _)) = chosen {
                    self.fire_event(id, Event::Shortcut(action));
                    return true;
                }
            }
        }

        // 2. Window-scoped shortcuts installed for this top-level window.
        if !suppress_plain_window_key {
        if let Some(sets) = self.window_shortcuts.get(&(window as usize)) {
            for (root, shortcuts) in sets {
                for shortcut in shortcuts {
                    let Some(action) = shortcut.action.as_ref() else {
                        continue;
                    };
                    if shortcut.matches_pressed(key, ctrl, shift, alt, meta) {
                        let root = *root;
                        let action = action.clone();
                        self.fire_event(root, Event::Shortcut(action));
                        return true;
                    }
                }
            }
        }
        }

        // 3. Modal custom dialogs: Escape rejects, plain Enter activates the
        // default button. Both run after shortcut matching so declared
        // shortcuts (e.g. an Escape shortcut on the dialog root) win.
        let entry = self
            .window_stack
            .iter()
            .find(|e| std::ptr::eq(e.window, window));
        let Some(entry) = entry else {
            return false;
        };
        if entry.is_main {
            return false;
        }
        let node = entry.node;
        let plain = !ctrl && !shift && !alt && !meta;
        if key == Key::Escape && plain {
            self.finish_modal_for_node(node, false);
            return true;
        }
        if key == Key::Enter && plain {
            if let Some(&default_id) = self.default_buttons.get(&(window as usize)) {
                if let Some(&button) = self.widgets.get(&default_id) {
                    if !button.is_null() && unsafe { gtk_widget_activate(button) } != 0 {
                        return true;
                    }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::parse_accelerator;
    use crate::shortcut::Key;

    #[test]
    fn parses_portable_accelerator_strings() {
        let (key, mods) = parse_accelerator("Ctrl+O").unwrap();
        assert_eq!(key, 'o' as u32);
        assert_eq!(mods, 1 << 2);
        let (key, mods) = parse_accelerator("Ctrl+Shift+S").unwrap();
        assert_eq!(key, 's' as u32);
        assert_eq!(mods, (1 << 2) | (1 << 0));
        let (key, mods) = parse_accelerator("F5").unwrap();
        assert_eq!(key, 0xffc2);
        assert_eq!(mods, 0);
        let _ = Key::F5;
    }
}
