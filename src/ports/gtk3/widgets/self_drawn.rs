use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::canvas::{DrawCommand, FontSpec};
use crate::input::{InputEvent, InputModifiers, KeyEvent};
use crate::shortcut::Key;
use crate::tree::{EltId, Event};
use crate::types::Color;
use std::ffi::{c_void, CStr};
use std::os::raw::c_char;

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let area = gtk_drawing_area_new();
    rsf_gtk_self_drawn_setup(area);
    callbacks::connect_self_drawn(area, self_ptr, id);
    let im = gtk_im_context_simple_new();
    if !im.is_null() {
        callbacks::connect_im_context(im, self_ptr, id);
        backend.im_contexts.insert(id, im);
    }
    backend.self_drawn_order.push(id);
    area
}

fn set_source(cr: *mut cairo_t, color: Color, fallback: Color) {
    let actual = if color == Color::Inherit { fallback } else { color };
    if let Some((r, g, b)) = support::color_rgb(actual) {
        unsafe {
            cairo_set_source_rgba(cr, r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, 1.0);
        }
    }
}

pub(crate) unsafe fn draw_canvas(
    cr: *mut cairo_t,
    commands: &[DrawCommand],
    theme: &crate::theme::Theme,
) {
    let mut stroke = theme.palette.foreground;
    let mut fill = theme.palette.background;
    let mut stroke_width = 1i32;
    let mut current_font: Option<FontSpec> = None;
    let mut clip_depth = 0usize;

    // Paint the theme backdrop first, matching the Qt/AppKit ports.
    set_source(cr, theme.palette.background, theme.palette.background);
    cairo_paint(cr);

    for cmd in commands {
        match cmd {
            DrawCommand::Clear(c) => {
                cairo_save(cr);
                set_source(cr, *c, theme.palette.background);
                cairo_paint(cr);
                cairo_restore(cr);
            }
            DrawCommand::SetColor(c) => {
                stroke = *c;
            }
            DrawCommand::SetFill(c) => {
                fill = *c;
            }
            DrawCommand::SetStrokeWidth(w) => {
                stroke_width = (*w).max(1);
            }
            DrawCommand::Line { x1, y1, x2, y2 } => {
                set_source(cr, stroke, theme.palette.foreground);
                cairo_set_line_width(cr, stroke_width as f64);
                cairo_new_path(cr);
                cairo_move_to(cr, *x1 as f64, *y1 as f64);
                cairo_line_to(cr, *x2 as f64, *y2 as f64);
                cairo_stroke(cr);
            }
            DrawCommand::Rect {
                x,
                y,
                w,
                h,
                fill: do_fill,
            } => {
                if *do_fill {
                    set_source(cr, fill, theme.palette.background);
                    cairo_new_path(cr);
                    cairo_rectangle(cr, *x as f64, *y as f64, *w as f64, *h as f64);
                    cairo_fill(cr);
                } else {
                    set_source(cr, stroke, theme.palette.foreground);
                    cairo_set_line_width(cr, stroke_width as f64);
                    cairo_new_path(cr);
                    cairo_rectangle(cr, *x as f64, *y as f64, *w as f64, *h as f64);
                    cairo_stroke(cr);
                }
            }
            DrawCommand::Ellipse {
                x,
                y,
                w,
                h,
                fill: do_fill,
            } => {
                if *do_fill {
                    set_source(cr, fill, theme.palette.background);
                } else {
                    set_source(cr, stroke, theme.palette.foreground);
                    cairo_set_line_width(cr, stroke_width as f64);
                }
                cairo_new_path(cr);
                rsf_cairo_ellipse(
                    cr,
                    *x as f64,
                    *y as f64,
                    *w as f64,
                    *h as f64,
                    if *do_fill { 1 } else { 0 },
                );
            }
            DrawCommand::RoundRect {
                x,
                y,
                w,
                h,
                radius,
                fill: do_fill,
            } => {
                if *do_fill {
                    set_source(cr, fill, theme.palette.background);
                } else {
                    set_source(cr, stroke, theme.palette.foreground);
                    cairo_set_line_width(cr, stroke_width as f64);
                }
                cairo_new_path(cr);
                rsf_cairo_round_rect(
                    cr,
                    *x as f64,
                    *y as f64,
                    *w as f64,
                    *h as f64,
                    *radius as f64,
                    if *do_fill { 1 } else { 0 },
                );
            }
            DrawCommand::PushClip { x, y, w, h } => {
                cairo_save(cr);
                cairo_new_path(cr);
                if *w <= 0 || *h <= 0 {
                    cairo_rectangle(cr, 0.0, 0.0, 0.0, 0.0);
                } else {
                    cairo_rectangle(cr, *x as f64, *y as f64, *w as f64, *h as f64);
                }
                cairo_clip(cr);
                clip_depth += 1;
            }
            DrawCommand::PopClip => {
                if clip_depth > 0 {
                    cairo_restore(cr);
                    clip_depth -= 1;
                }
            }
            DrawCommand::Image {
                image,
                x,
                y,
                w,
                h,
            } => {
                if image.is_empty() || *w <= 0 || *h <= 0 {
                    continue;
                }
                rsf_cairo_draw_rgba(
                    cr,
                    image.rgba().as_ptr(),
                    image.width() as i32,
                    image.height() as i32,
                    *x as f64,
                    *y as f64,
                    *w as f64,
                    *h as f64,
                );
            }
            DrawCommand::SetFont(font) => {
                current_font = Some(font.clone());
            }
            DrawCommand::Text { x, y, text } => {
                set_source(cr, stroke, theme.palette.foreground);
                cairo_set_line_width(cr, 1.0);
                let font = current_font
                    .clone()
                    .unwrap_or_else(|| theme.ui_font.clone());
                let family = support::cstring(&font.family);
                let text_c = support::cstring(text);
                rsf_cairo_draw_text(
                    cr,
                    family.as_ptr(),
                    font.size,
                    if font.bold { 1 } else { 0 },
                    if font.italic { 1 } else { 0 },
                    if font.underline { 1 } else { 0 },
                    *x as f64,
                    *y as f64,
                    text_c.as_ptr(),
                );
            }
        }
    }

    while clip_depth > 0 {
        cairo_restore(cr);
        clip_depth -= 1;
    }
}

fn named_key(keyval: u32) -> Option<Key> {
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
        _ => return None,
    })
}

unsafe fn event_modifiers(state: u32) -> InputModifiers {
    InputModifiers {
        ctrl: state & (1 << 2) != 0,
        shift: state & (1 << 0) != 0,
        alt: state & (1 << 3) != 0,
        meta: super::super::shortcuts::meta_pressed(state),
    }
}

unsafe fn event_produced_text(event: *mut c_void, unicode: u32) -> String {
    let mut buf = [0u8; 64];
    let n = rsf_event_key_text(event, buf.as_mut_ptr() as *mut c_char, buf.len() as i32);
    if n > 0 {
        let len = (n as usize).min(buf.len());
        return String::from_utf8_lossy(&buf[..len]).into_owned();
    }
    char::from_u32(unicode)
        .filter(|c| !c.is_control())
        .map(|c| c.to_string())
        .unwrap_or_default()
}

unsafe fn decode_command_chord(
    keyval: u32,
    modifiers: InputModifiers,
    produced: &str,
    repeat: bool,
) -> Option<InputEvent> {
    if !(modifiers.meta || (modifiers.ctrl && !modifiers.alt)) {
        return None;
    }
    let printable: String = produced.chars().filter(|c| !c.is_control()).collect();
    if (0x20..=0x7e).contains(&keyval) {
        if let Some(mut ch) = char::from_u32(keyval) {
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
    }
    printable.chars().next().map(|ch| {
        InputEvent::Key(KeyEvent {
            key: Key::Char(ch),
            modifiers,
            text: String::new(),
            repeat,
        })
    })
}

/// Decode named keys and command chords directly. Printable text is left to
/// the IM context so IME composition, dead keys and layout handling work; if
/// the IM context does not consume the event, `decode_key_event` handles it as
/// a printable key event.
unsafe fn decode_special_key(event: *mut c_void, repeat: bool) -> Option<InputEvent> {
    let (mut keyval, mut state, mut unicode) = (0u32, 0u32, 0u32);
    if rsf_event_key(event, &mut keyval, &mut state, &mut unicode) == 0 {
        return None;
    }
    let modifiers = event_modifiers(state);
    if let Some(key) = named_key(keyval) {
        return Some(InputEvent::Key(KeyEvent {
            key,
            modifiers,
            text: String::new(),
            repeat,
        }));
    }
    let produced = event_produced_text(event, unicode);
    decode_command_chord(keyval, modifiers, &produced, repeat)
}

pub(crate) unsafe fn decode_key_event(event: *mut c_void, repeat: bool) -> Option<InputEvent> {
    let (mut keyval, mut state, mut unicode) = (0u32, 0u32, 0u32);
    if rsf_event_key(event, &mut keyval, &mut state, &mut unicode) == 0 {
        return None;
    }
    let modifiers = event_modifiers(state);
    if let Some(key) = named_key(keyval) {
        return Some(InputEvent::Key(KeyEvent {
            key,
            modifiers,
            text: String::new(),
            repeat,
        }));
    }
    let produced = event_produced_text(event, unicode);
    let printable: String = produced.chars().filter(|c| !c.is_control()).collect();
    let command_chord = modifiers.meta || (modifiers.ctrl && !modifiers.alt);
    if !command_chord {
        if let Some(ch) = printable.chars().next() {
            return Some(InputEvent::Key(KeyEvent {
                key: Key::Char(ch),
                modifiers,
                text: printable,
                repeat,
            }));
        }
        return None;
    }
    decode_command_chord(keyval, modifiers, &produced, repeat)
}

pub(crate) unsafe fn attach_im_window(
    backend: &Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
) {
    if widget.is_null() {
        return;
    }
    let Some(&im) = backend.im_contexts.get(&id) else {
        return;
    };
    if im.is_null() {
        return;
    }
    let window = gtk_widget_get_window(widget);
    if !window.is_null() {
        gtk_im_context_set_client_window(im, window);
    }
}

pub(crate) unsafe fn handle_key_press(
    backend: &mut Gtk3Backend,
    id: EltId,
    event: *mut c_void,
) -> i32 {
    let (mut keyval, mut state, mut _unicode) = (0u32, 0u32, 0u32);
    if rsf_event_key(event, &mut keyval, &mut state, &mut _unicode) == 0 {
        return 0;
    }
    // GDK does not expose an auto-repeat flag on GdkEventKey; derive it from
    // whether this key is still held since its last press (cleared on
    // key-release-event).
    let repeat = backend
        .self_drawn_pressed
        .get(&id)
        .map_or(false, |held| held.contains(&keyval));
    if !repeat {
        backend
            .self_drawn_pressed
            .entry(id)
            .or_default()
            .push(keyval);
    }
    backend
        .self_drawn_modifiers
        .insert(id, event_modifiers(state));
    if let Some(input) = decode_special_key(event, repeat) {
        backend.fire_event(id, Event::Input(input));
        return 1;
    }
    if let Some(&im) = backend.im_contexts.get(&id) {
        if !im.is_null() && gtk_im_context_filter_keypress(im, event as *mut GdkEvent) != 0 {
            return 1;
        }
    }
    if let Some(input) = decode_key_event(event, repeat) {
        backend.fire_event(id, Event::Input(input));
        1
    } else {
        0
    }
}

pub(crate) unsafe fn handle_key_release(
    backend: &mut Gtk3Backend,
    id: EltId,
    event: *mut c_void,
) {
    let (mut keyval, mut _state, mut _unicode) = (0u32, 0u32, 0u32);
    if rsf_event_key(event, &mut keyval, &mut _state, &mut _unicode) == 0 {
        return;
    }
    let mut empty = false;
    if let Some(held) = backend.self_drawn_pressed.get_mut(&id) {
        if let Some(pos) = held.iter().position(|&k| k == keyval) {
            held.remove(pos);
        }
        empty = held.is_empty();
    }
    if empty {
        backend.self_drawn_pressed.remove(&id);
    }
}

pub(crate) unsafe fn handle_focus(backend: &mut Gtk3Backend, id: EltId, focused: bool) {
    if !focused {
        backend.self_drawn_pressed.remove(&id);
        if backend
            .self_drawn_preedit
            .get(&id)
            .map_or(false, |s| !s.is_empty())
        {
            backend.self_drawn_preedit.insert(id, String::new());
        }
    }
    if let Some(&im) = backend.im_contexts.get(&id) {
        if !im.is_null() {
            if focused {
                gtk_im_context_focus_in(im);
            } else {
                gtk_im_context_focus_out(im);
            }
        }
    }
    backend.fire_event(id, Event::Input(InputEvent::Focus(focused)));
}

pub(crate) unsafe fn on_im_commit(
    backend: &mut Gtk3Backend,
    id: EltId,
    _im: *mut GtkIMContext,
    text: &str,
) {
    if text.is_empty() {
        return;
    }
    let had_preedit = backend
        .self_drawn_preedit
        .get(&id)
        .map_or(false, |s| !s.is_empty());
    if had_preedit {
        backend.self_drawn_preedit.insert(id, String::new());
    }
    if had_preedit || text.chars().count() > 1 {
        backend.fire_event(id, Event::Input(InputEvent::Text(text.to_string())));
        if had_preedit {
            backend.fire_event(
                id,
                Event::Input(InputEvent::Preedit {
                    text: String::new(),
                    cursor: None,
                }),
            );
        }
    } else if let Some(ch) = text.chars().next() {
        let modifiers = backend
            .self_drawn_modifiers
            .get(&id)
            .copied()
            .unwrap_or_default();
        backend.fire_event(
            id,
            Event::Input(InputEvent::Key(KeyEvent {
                key: Key::Char(ch),
                modifiers,
                text: text.to_string(),
                repeat: false,
            })),
        );
    }
}

pub(crate) unsafe fn on_im_preedit_changed(
    backend: &mut Gtk3Backend,
    id: EltId,
    im: *mut GtkIMContext,
) {
    let mut cursor = -1i32;
    let ptr = rsf_gtk_im_context_get_preedit(im, &mut cursor);
    let text = if ptr.is_null() {
        String::new()
    } else {
        let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        g_free(ptr as *mut c_void);
        s
    };
    let previous = backend
        .self_drawn_preedit
        .get(&id)
        .cloned()
        .unwrap_or_default();
    if previous == text {
        return;
    }
    backend.self_drawn_preedit.insert(id, text.clone());
    let cursor = if text.is_empty() {
        None
    } else if cursor >= 0 {
        Some(cursor as usize)
    } else {
        None
    };
    backend.fire_event(id, Event::Input(InputEvent::Preedit { text, cursor }));
}
