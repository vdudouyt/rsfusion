//! Keyboard shortcuts for views declaring `<Shortcut>` elements.
//!
//! AppKit's window-level shortcut system works through key equivalents on menu
//! items, but the framework's `<Shortcut>` list is independent of any menu and
//! must fire even when no menu bar exists. `NSEvent`'s local key monitor is the
//! closest equivalent of Qt's `QShortcut` with `Qt::WindowShortcut` context: it
//! sees every key-down destined for this application before the responder
//! chain does, so a match can fire [`Event::Shortcut`] and swallow the event
//! by returning `nil`.
//!
//! Modifier choice: the framework's `Ctrl` is macOS **Command**, the same way
//! Qt maps portable `Ctrl` to Command on this platform. `Alt` is Option and
//! `Shift` is Shift; a physical Control key is not part of the vocabulary and
//! therefore does not match. Matching is exact across the three bits, so
//! `Ctrl+Z` does not fire for `Ctrl+Shift+Z`.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventModifierFlags};
use std::ptr::NonNull;

use block2::RcBlock;

use super::super::AppKitBackend;
use super::{has_key_monitor, store_key_monitor};
use crate::shortcut::{Key, Modifiers, Shortcut};
use crate::tree::{EltId, Event};

/// A shortcut that has been reduced to what the event monitor needs.
struct Binding {
    key: Key,
    mods: Modifiers,
    action: String,
}

/// The shortcuts owned by one window.
///
/// AppKit has no per-window shortcut object like Qt's `QShortcut`; there is
/// only one application-wide key monitor. Scoping the bindings by the window
/// they were installed for recreates Qt's `Qt::WindowShortcut` context: the
/// main view's shortcuts stay installed while a dialog is up, the dialog's own
/// shortcuts take over while its window is key, and the main ones work again
/// when the dialog closes.
struct BindingSet {
    window: usize,
    root: EltId,
    bindings: Vec<Binding>,
}

thread_local! {
    static BINDINGS: RefCell<Vec<BindingSet>> = const { RefCell::new(Vec::new()) };
    /// The live backend. A monitor is installed once per process and may
    /// outlive an install call, so the pointer is looked up per event rather
    /// than captured.
    static BACKEND: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn install(backend: &mut AppKitBackend, root: EltId, shortcuts: &[Shortcut]) {
    // The top of the window stack is the window these shortcuts belong to:
    // the main window for the view, the dialog window while it is modal.
    let window = backend
        .window_stack
        .last()
        .and_then(|id| backend.windows.get(id))
        .map(|entry| Retained::as_ptr(&entry.window) as usize)
        .unwrap_or(0);

    let bindings = shortcuts
        .iter()
        .map(|shortcut| Binding {
            key: shortcut.key,
            mods: shortcut.mods,
            action: shortcut.action.clone().unwrap_or_default(),
        })
        .collect::<Vec<_>>();
    BINDINGS.with(|current| {
        let mut sets = current.borrow_mut();
        sets.retain(|set| set.window != window);
        if !bindings.is_empty() {
            sets.push(BindingSet {
                window,
                root,
                bindings,
            });
        }
    });
    BACKEND.with(|current| current.set(backend as *mut AppKitBackend as usize));

    if shortcuts.is_empty() || has_key_monitor() {
        return;
    }

    // The block returns the same event for anything it does not consume. A
    // matched event returns null, which tells AppKit to stop dispatching it.
    let block: RcBlock<dyn Fn(NonNull<NSEvent>) -> *mut NSEvent> =
        RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
            let matched = match_shortcut(unsafe { event.as_ref() });
            let Some((root, action)) = matched else {
                return event.as_ptr();
            };

            let backend = BACKEND.with(|current| current.get());
            if backend != 0 {
                unsafe {
                    (*(backend as *mut AppKitBackend)).fire_event(root, Event::Shortcut(action));
                }
            }
            std::ptr::null_mut()
        });

    let token = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
    };
    if let Some(token) = token {
        // The monitor copies the block; the token is what `removeMonitor:`
        // expects. `quit` deliberately leaves both in place.
        store_key_monitor(token);
    }
}

/// The root and action string of the shortcut that matches `event`, if any.
///
/// Only the bindings installed for the current key window are considered.
fn match_shortcut(event: &NSEvent) -> Option<(EltId, String)> {
    let key = key_of_event(event)?;
    let flags = event.modifierFlags();
    let command = flags.contains(NSEventModifierFlags::Command);
    let option = flags.contains(NSEventModifierFlags::Option);
    let shift = flags.contains(NSEventModifierFlags::Shift);

    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    let key_window = app
        .keyWindow()
        .map(|window| Retained::as_ptr(&window) as usize)
        .unwrap_or(0);

    BINDINGS.with(|sets| {
        let sets = sets.borrow();
        // With no key window (the application is not active), there is
        // nothing to scope by; use the most recently installed set so a
        // shortcut still works when the window never became key (a
        // programmatic `sendEvent:`, or the first keystroke after activation).
        let set = if key_window == 0 {
            sets.last()
        } else {
            sets.iter().find(|set| set.window == key_window)
        }?;
        set.bindings
            .iter()
            .find(|binding| {
                binding.mods.ctrl == command
                    && binding.mods.alt == option
                    && binding.mods.shift == shift
                    && keys_match(binding.key, key)
            })
            .map(|binding| (set.root, binding.action.clone()))
    })
}

/// Whether the declared key and the key that was pressed are the same.
///
/// Letters compare case-insensitively because a declared `"Z"` and a physical
/// `z` are the same shortcut in the portable vocabulary; AppKit's
/// `charactersIgnoringModifiers` applies Shift, so `Ctrl+Shift+Z` arrives as
/// an uppercase `Z` even though Shift is already part of the modifier mask.
fn keys_match(declared: Key, pressed: Key) -> bool {
    match (declared, pressed) {
        (Key::Char(a), Key::Char(b)) => a == b || a.eq_ignore_ascii_case(&b),
        (a, b) => a == b,
    }
}

/// Decode the key from an event.
///
/// Non-character keys are matched by hardware key code (ANSI layout, which is
/// what `NSEvent.keyCode()` reports) because their characters are private-use
/// code points that vary by layout. Ordinary characters come from
/// `charactersIgnoringModifiers`, which still applies Shift.
fn key_of_event(event: &NSEvent) -> Option<Key> {
    if let Some(key) = key_from_key_code(event.keyCode()) {
        return Some(key);
    }

    let chars = event.charactersIgnoringModifiers()?;
    let text = chars.to_string();
    let mut chars = text.chars();
    let first = chars.next()?;
    if chars.next().is_some() {
        // Multi-character input (an IME composition, for example) is not a
        // shortcut.
        return None;
    }

    Some(match first {
        '\u{1b}' => Key::Escape,
        '\r' | '\u{3}' => Key::Enter,
        '\t' => Key::Tab,
        '\u{8}' | '\u{7f}' => Key::Backspace,
        c => Key::Char(c),
    })
}

/// Hardware key codes for the keys that do not produce a printable character.
fn key_from_key_code(code: u16) -> Option<Key> {
    Some(match code {
        36 | 76 => Key::Enter,
        48 => Key::Tab,
        51 => Key::Backspace,
        53 => Key::Escape,
        114 => Key::Insert,
        115 => Key::Home,
        116 => Key::PageUp,
        117 => Key::Delete,
        119 => Key::End,
        121 => Key::PageDown,
        122 => Key::F1,
        120 => Key::F2,
        99 => Key::F3,
        118 => Key::F4,
        96 => Key::F5,
        97 => Key::F6,
        98 => Key::F7,
        100 => Key::F8,
        101 => Key::F9,
        109 => Key::F10,
        103 => Key::F11,
        111 => Key::F12,
        123 => Key::Left,
        124 => Key::Right,
        125 => Key::Down,
        126 => Key::Up,
        _ => return None,
    })
}
