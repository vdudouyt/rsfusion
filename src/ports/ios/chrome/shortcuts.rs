//! Hardware-keyboard shortcuts for view and widget declarations.
//!
//! UIKit's `UIKeyCommand` is the declarative hardware-keyboard mechanism: every
//! window and widget binding is reduced to a unique `(key, modifiers)` pair and
//! installed as a command on the root and dialog view controllers. All commands
//! share one fixed selector, `triggerKeyCommand:`, and carry a numeric binding
//! index in `propertyList`; the backend resolves the active window and the
//! focused widget from that index. No selectors are generated dynamically.
//!
//! Modifier mapping matches the AppKit port: portable `Ctrl` is Command, `Alt`
//! is Option, `Shift` is Shift and physical Control (outside the portable
//! vocabulary) is treated as an extra modifier that prevents a match. Matching
//! is exact across the three portable bits.

use objc2::rc::Retained;
use objc2::sel;
use objc2_foundation::NSNumber;
use objc2_ui_kit::{
    UIKeyCommand, UIKeyInputDelete, UIKeyInputDownArrow, UIKeyInputEnd, UIKeyInputEscape,
    UIKeyInputF10, UIKeyInputF11, UIKeyInputF12, UIKeyInputF2, UIKeyInputF3, UIKeyInputF4,
    UIKeyInputF5, UIKeyInputF6, UIKeyInputF7, UIKeyInputF8, UIKeyInputF9, UIKeyInputHome,
    UIKeyInputLeftArrow, UIKeyInputPageDown, UIKeyInputPageUp, UIKeyInputRightArrow,
    UIKeyInputUpArrow, UIKeyModifierFlags, UIView,
};

use super::super::{support, IosBackend};
use crate::shortcut::{keys_match, Key, Modifiers, Shortcut};
use crate::tree::{EltId, Event};

/// Install the window-scoped shortcuts for the window currently on top.
pub(crate) fn install(backend: &mut IosBackend, root: EltId, shortcuts: &[Shortcut]) {
    let window = backend.window_stack.last().copied().unwrap_or(root);
    if shortcuts.is_empty() {
        backend.window_shortcuts.remove(&window);
    } else {
        backend
            .window_shortcuts
            .insert(window, (root, shortcuts.to_vec()));
    }
    refresh(backend);
}

/// Rebuild the command table and push it to every responder that may own the
/// keyboard. Called after shortcut installs/updates, widget destruction and
/// dialog creation/teardown.
pub(crate) fn refresh(backend: &mut IosBackend) {
    let mut specs: Vec<(Key, Modifiers)> = Vec::new();
    let mut push = |shortcut: &Shortcut| {
        if command_input(shortcut.key).is_none() {
            return;
        }
        if !specs
            .iter()
            .any(|&(key, mods)| key == shortcut.key && mods == shortcut.mods)
        {
            specs.push((shortcut.key, shortcut.mods));
        }
    };
    for (_, shortcuts) in backend.window_shortcuts.values() {
        for shortcut in shortcuts {
            push(shortcut);
        }
    }
    for shortcuts in backend.widget_shortcuts.values() {
        for shortcut in shortcuts {
            if shortcut.action.is_some() {
                push(shortcut);
            }
        }
    }
    for shortcut in super::toolbar_shortcuts() {
        if command_input(shortcut.key).is_some() {
            let key = shortcut.key;
            let mods = shortcut.mods;
            if !specs.iter().any(|&(k, m)| k == key && m == mods) {
                specs.push((key, mods));
            }
        }
    }

    let mtm = backend.mtm();
    let mut commands = Vec::with_capacity(specs.len());
    for (index, &(key, mods)) in specs.iter().enumerate() {
        let Some(input) = command_input(key) else {
            continue;
        };
        let number = NSNumber::numberWithUnsignedLongLong(index as u64);
        // SAFETY: the selector `triggerKeyCommand:` is implemented by both
        // controller classes; the property list is a retained NSNumber.
        let command = unsafe {
            let property = support::as_object(&*number);
            UIKeyCommand::commandWithTitle_image_action_input_modifierFlags_propertyList(
                &support::ns_string(""),
                None,
                sel!(triggerKeyCommand:),
                &support::ns_string(&input),
                key_modifier_flags(mods),
                Some(property),
                mtm,
            )
        };
        // Execute app shortcuts before UIKit's focus/text-editing defaults, so
        // Enter/Escape bindings still fire while a text control is focused.
        command.setWantsPriorityOverSystemBehavior(true);
        commands.push(command);
    }
    backend.key_command_specs = specs;
    backend.root_controller.set_key_commands(commands.clone());
    for entry in backend.windows.values() {
        if let Some(controller) = &entry.controller {
            controller.set_key_commands(commands.clone());
        }
    }
}

/// Clear commands from the controllers when the backend shuts down.
pub(super) fn clear() {
    // Command arrays live inside the controllers; the backend's drop clears
    // their backend pointers, so stale commands become no-ops until release.
}

/// Parse the portable toolbar/menu shortcut spelling (`"Ctrl+O"`,
/// `"Alt+F4"`, `"Shift+Z"`, `"Meta+Q"`) into the same key/modifier pair used by
/// view shortcuts. `Ctrl`/`Cmd`/`Command`/`Meta` map onto the portable Ctrl bit
/// (UIKit Command), matching the AppKit port.
pub(crate) fn parse_shortcut_spec(text: &str) -> Option<(Key, Modifiers)> {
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
    let key = Key::parse(key_text.trim())?;
    let mut mods = Modifiers::default();
    for part in parts {
        match part.trim() {
            "Ctrl" | "Control" | "Cmd" | "Command" | "Meta" => mods.ctrl = true,
            "Alt" | "Option" => mods.alt = true,
            "Shift" => mods.shift = true,
            _ => {}
        }
    }
    Some((key, mods))
}

fn key_modifier_flags(mods: Modifiers) -> UIKeyModifierFlags {
    let mut flags = UIKeyModifierFlags::empty();
    if mods.ctrl {
        flags |= UIKeyModifierFlags::Command;
    }
    if mods.shift {
        flags |= UIKeyModifierFlags::Shift;
    }
    if mods.alt {
        flags |= UIKeyModifierFlags::Alternate;
    }
    flags
}

/// The `UIKeyCommand` input string for a portable key. Function and navigation
/// keys use UIKit's named input constants; ordinary characters are lower-cased
/// because Shift is carried separately in the modifier mask.
fn command_input(key: Key) -> Option<String> {
    Some(match key {
        Key::Char(c) => c.to_lowercase().to_string(),
        Key::Delete | Key::Backspace => unsafe { UIKeyInputDelete }.to_string(),
        Key::Escape => unsafe { UIKeyInputEscape }.to_string(),
        Key::Enter => "\r".to_string(),
        Key::Tab => "\t".to_string(),
        Key::Insert => "\u{f727}".to_string(),
        Key::Home => unsafe { UIKeyInputHome }.to_string(),
        Key::End => unsafe { UIKeyInputEnd }.to_string(),
        Key::PageUp => unsafe { UIKeyInputPageUp }.to_string(),
        Key::PageDown => unsafe { UIKeyInputPageDown }.to_string(),
        Key::Left => unsafe { UIKeyInputLeftArrow }.to_string(),
        Key::Right => unsafe { UIKeyInputRightArrow }.to_string(),
        Key::Up => unsafe { UIKeyInputUpArrow }.to_string(),
        Key::Down => unsafe { UIKeyInputDownArrow }.to_string(),
        Key::F1 => "\u{f704}".to_string(),
        Key::F2 => unsafe { UIKeyInputF2 }.to_string(),
        Key::F3 => unsafe { UIKeyInputF3 }.to_string(),
        Key::F4 => unsafe { UIKeyInputF4 }.to_string(),
        Key::F5 => unsafe { UIKeyInputF5 }.to_string(),
        Key::F6 => unsafe { UIKeyInputF6 }.to_string(),
        Key::F7 => unsafe { UIKeyInputF7 }.to_string(),
        Key::F8 => unsafe { UIKeyInputF8 }.to_string(),
        Key::F9 => unsafe { UIKeyInputF9 }.to_string(),
        Key::F10 => unsafe { UIKeyInputF10 }.to_string(),
        Key::F11 => unsafe { UIKeyInputF11 }.to_string(),
        Key::F12 => unsafe { UIKeyInputF12 }.to_string(),
    })
}

/// Resolve a `triggerKeyCommand:` callback against the focused widget and the
/// active window, then fire `Event::Shortcut` on the owning node.
pub(crate) fn handle_key_command(
    backend: &mut IosBackend,
    token: usize,
    flags: UIKeyModifierFlags,
) {
    let Some(&(key, mods)) = backend.key_command_specs.get(token) else {
        return;
    };
    let command = flags.contains(UIKeyModifierFlags::Command);
    let shift = flags.contains(UIKeyModifierFlags::Shift);
    let option = flags.contains(UIKeyModifierFlags::Alternate);
    // Physical Control is outside the portable vocabulary, so it behaves like
    // Qt's Meta bit in `Modifiers::matches` and defeats a match.
    let meta = flags.contains(UIKeyModifierFlags::Control);
    if !mods.matches(command, shift, option, meta) {
        return;
    }

    let best = match_widget_shortcuts(backend, key, command, shift, option, meta);
    if let Some((target, action)) = best {
        backend.fire_event(target, Event::Shortcut(action));
        return;
    }

    if backend.modals.is_empty() {
        if let Some(shortcut) = super::toolbar_shortcuts().into_iter().find(|shortcut| {
            shortcut.mods.matches(command, shift, option, meta) && keys_match(shortcut.key, key)
        }) {
            backend.fire_event(shortcut.root, Event::MenuAction(shortcut.action));
            return;
        }
    }

    let active_window = backend
        .modals
        .last()
        .map(|modal| modal.window)
        .or_else(|| backend.window_stack.first().copied());
    let Some(window) = active_window else {
        return;
    };
    let matched = backend
        .window_shortcuts
        .get(&window)
        .and_then(|(root, shortcuts)| {
            shortcuts
                .iter()
                .find(|shortcut| shortcut.matches_pressed(key, command, shift, option, meta))
                .map(|shortcut| (*root, shortcut.action.clone().unwrap_or_default()))
        });
    if let Some((root, action)) = matched {
        backend.fire_event(root, Event::Shortcut(action));
    }
}

/// Widget-scoped matching: only a binding on the focused widget or one of its
/// ancestors may match. Exact targets win over ancestors; deeper ancestors win
/// over shallower ones, like the AppKit and Win32 ports.
fn match_widget_shortcuts(
    backend: &IosBackend,
    key: Key,
    command: bool,
    shift: bool,
    option: bool,
    meta: bool,
) -> Option<(EltId, String)> {
    let active_window = backend
        .modals
        .last()
        .map(|modal| modal.window)
        .or_else(|| backend.window_stack.first().copied())?;
    let focused = backend.focused_widget?;
    if backend.window_of.get(&focused).copied() != Some(active_window) {
        return None;
    }
    let focused_view = backend.widgets.get(&focused)?.clone();
    let mut best: Option<(EltId, String, Retained<UIView>, bool)> = None;
    for (&id, shortcuts) in &backend.widget_shortcuts {
        if shortcuts.is_empty() {
            continue;
        }
        let Some(target_view) = backend.widgets.get(&id) else {
            continue;
        };
        let exact = id == focused;
        if !exact && !focused_view.isDescendantOfView(target_view) {
            continue;
        }
        for shortcut in shortcuts {
            let Some(action) = shortcut.action.as_ref() else {
                continue;
            };
            if shortcut.matches_pressed(key, command, shift, option, meta) {
                let replace = match &best {
                    None => true,
                    Some((_, _, best_view, best_exact)) => {
                        if exact != *best_exact {
                            exact
                        } else {
                            target_view.isDescendantOfView(best_view)
                        }
                    }
                };
                if replace {
                    best = Some((id, action.clone(), target_view.clone(), exact));
                }
                break;
            }
        }
    }
    best.map(|(id, action, _, _)| (id, action))
}
