use super::super::{support, Win32Backend};
use crate::types::Color;
use windows_sys::Win32::UI::Controls::Dialogs::*;

pub(crate) fn pick(backend: &Win32Backend, initial: Color) -> Option<Color> {
    let mut custom = [0xffffffu32; 16];
    let start = support::colorref(initial).map(|c| c.0).unwrap_or(0);
    let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
    cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
    cc.hwndOwner = backend.current_top().0;
    cc.rgbResult = start;
    cc.lpCustColors = custom.as_mut_ptr();
    cc.Flags = CC_FULLOPEN | CC_RGBINIT;
    let ok = unsafe { ChooseColorW(&mut cc) };
    if ok == 0 {
        return None;
    }
    Some(support::color_from_ref(
        windows::Win32::Foundation::COLORREF(cc.rgbResult),
    ))
}
