use super::super::Win32Backend;
use super::menu_bar;
use crate::menu::MenuItem;

pub(crate) fn show(backend: &mut Win32Backend, items: &[MenuItem]) -> Option<usize> {
    menu_bar::popup_at_cursor(backend, backend.current_top(), items)
}
