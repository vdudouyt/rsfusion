//! `QFontDialog::getFont`.

use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::types::Font;
use std::mem::MaybeUninit;

const QFONT_STYLE_NORMAL: i32 = 0;
const QFONT_STYLE_ITALIC: i32 = 1;
const QFONT_WEIGHT_NORMAL: i32 = 50;
const QFONT_WEIGHT_BOLD: i32 = 75;
const QFONT_MEDIUM: i32 = 57;

pub(super) fn pick(backend: &mut Qt5Backend, initial: Font) -> Option<Font> {
    let parent = match backend.window_stack.last() {
        Some(entry) => entry.widget as *mut QWidget,
        None => backend.main_window as *mut QWidget,
    };

    let title = QString::from_str("Select Font");
    let family = QString::from_str(&initial.family);

    let mut seed = MaybeUninit::<QFont>::uninit();
    let mut result = MaybeUninit::<QFont>::uninit();
    let mut ok = false;

    unsafe {
        QFont_init(seed.as_mut_ptr());
        let seed_ptr = seed.as_mut_ptr();
        QFont_setFamily(seed_ptr, &family);
        QFont_setPointSize(seed_ptr, initial.point_size);
        QFont_setWeight(
            seed_ptr,
            if initial.bold {
                QFONT_WEIGHT_BOLD
            } else {
                QFONT_WEIGHT_NORMAL
            },
        );
        QFont_setStyle(
            seed_ptr,
            if initial.italic {
                QFONT_STYLE_ITALIC
            } else {
                QFONT_STYLE_NORMAL
            },
        );
        QFont_setUnderline(seed_ptr, initial.underline);
        QFont_setStrikeOut(seed_ptr, initial.strikeout);

        QFontDialog_getFont(result.as_mut_ptr(), &mut ok, seed_ptr, parent, &title, 0);

        QFont_destroy(seed_ptr);
        drop(family);
        drop(title);

        if !ok {
            QFont_destroy(result.as_mut_ptr());
            return None;
        }

        let result_ptr = result.as_mut_ptr();
        let mut chosen_family = MaybeUninit::<QString>::uninit();
        QFont_family(chosen_family.as_mut_ptr(), result_ptr);
        let chosen_family = chosen_family.assume_init();
        let chosen = Font {
            family: chosen_family.to_string_lossy(),
            point_size: QFont_pointSize(result_ptr),
            bold: QFont_weight(result_ptr) > QFONT_MEDIUM,
            italic: QFont_style(result_ptr) != QFONT_STYLE_NORMAL,
            underline: QFont_underline(result_ptr),
            strikeout: QFont_strikeOut(result_ptr),
        };
        drop(chosen_family);
        QFont_destroy(result_ptr);
        Some(chosen)
    }
}
