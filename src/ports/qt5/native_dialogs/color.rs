//! `QColorDialog::getColor`.

use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::types::Color;
use std::mem::MaybeUninit;
use std::os::raw::c_int;

pub(super) fn pick(backend: &mut Qt5Backend, initial: Color) -> Option<Color> {
    let parent = match backend.window_stack.last() {
        Some(entry) => entry.widget,
        None => backend.main_window as *mut QWidget,
    };

    let title = QString::from_str("Select Color");
    let mut seed = MaybeUninit::<QColor>::uninit();

    unsafe {
        QColor_initRgba(seed.as_mut_ptr(), to_rgba(initial));
        let seed = seed.assume_init();

        let chosen = QColorDialog_getColor(&seed, parent, &title, 0);
        drop(title);

        // Qt 5 has no `bool *ok` overload; a cancelled dialog hands back an
        // invalid QColor, whose first field (`Spec`) is `Invalid == 0`.
        if !is_valid(&chosen) {
            return None;
        }

        let (mut r, mut g, mut b, mut a) = (0, 0, 0, 0);
        QColor_getRgb(&chosen, &mut r, &mut g, &mut b, &mut a);
        Some(from_rgb(r, g, b))
    }
}

/// Seed color as a packed `0xAARRGGBB`. `Inherit` has no value of its own, so
/// the dialog starts from opaque black.
fn to_rgba(color: Color) -> u32 {
    match color {
        Color::Inherit | Color::Black => 0xFF00_0000,
        Color::White => 0xFFFF_FFFF,
        Color::Red => 0xFFFF_0000,
        Color::Green => 0xFF00_FF00,
        Color::Blue => 0xFF00_00FF,
        Color::Custom(r, g, b) => 0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32,
    }
}

/// Collapse the picked RGB triple back onto the named palette variants; every
/// other color is a `Custom` one.
fn from_rgb(r: c_int, g: c_int, b: c_int) -> Color {
    match (r, g, b) {
        (0, 0, 0) => Color::Black,
        (255, 255, 255) => Color::White,
        (255, 0, 0) => Color::Red,
        (0, 255, 0) => Color::Green,
        (0, 0, 255) => Color::Blue,
        _ => Color::Custom(r as u8, g as u8, b as u8),
    }
}

/// `QColor::isValid()` is header-inline and unexported, but it is just
/// `cspec != Invalid`; `cspec` is the leading 4-byte `Spec` field.
fn is_valid(color: &QColor) -> bool {
    // SAFETY: QColor is 16 bytes laid out as the `Spec` tag followed by its
    // 12-byte color union, and the reference is naturally aligned.
    unsafe { *(color as *const QColor as *const c_int) != 0 }
}
