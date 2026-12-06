use super::super::{support, Win32Backend};
use crate::types::Font;
use windows_sys::Win32::Graphics::Gdi::{FW_BOLD, FW_NORMAL, LOGFONTW};
use windows_sys::Win32::UI::Controls::Dialogs::*;

pub(crate) fn pick(backend: &Win32Backend, initial: Font) -> Option<Font> {
    let scale = support::scale_of(backend.current_top());
    let mut lf: LOGFONTW = unsafe { std::mem::zeroed() };
    let name: Vec<u16> = initial
        .family
        .encode_utf16()
        .take(lf.lfFaceName.len() - 1)
        .collect();
    lf.lfFaceName[..name.len()].copy_from_slice(&name);
    let point = if initial.point_size > 0 {
        initial.point_size
    } else {
        9
    };
    lf.lfHeight = -((point * (scale * 96.0) as i32 + 36) / 72);
    lf.lfWeight = if initial.bold {
        FW_BOLD as i32
    } else {
        FW_NORMAL as i32
    };
    lf.lfItalic = u8::from(initial.italic);
    lf.lfUnderline = u8::from(initial.underline);
    lf.lfStrikeOut = u8::from(initial.strikeout);
    let mut cf: CHOOSEFONTW = unsafe { std::mem::zeroed() };
    cf.lStructSize = std::mem::size_of::<CHOOSEFONTW>() as u32;
    cf.hwndOwner = backend.current_top().0;
    cf.lpLogFont = &mut lf;
    cf.iPointSize = point * 10;
    cf.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_EFFECTS;
    let ok = unsafe { ChooseFontW(&mut cf) };
    if ok == 0 {
        return None;
    }
    let len = lf.lfFaceName.iter().position(|&c| c == 0).unwrap_or(0);
    Some(Font {
        family: String::from_utf16_lossy(&lf.lfFaceName[..len]),
        point_size: (cf.iPointSize / 10).max(1),
        bold: lf.lfWeight >= FW_BOLD as i32,
        italic: lf.lfItalic != 0,
        underline: lf.lfUnderline != 0,
        strikeout: lf.lfStrikeOut != 0,
    })
}
