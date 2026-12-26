use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::EltId;

pub(super) unsafe fn create(
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let area = gtk_drawing_area_new();
    // Keep the natural height at one pixel; an explicit width/height simply
    // gives the area more room, and the line is still drawn centred at 1px.
    gtk_widget_set_size_request(area, -1, 1);
    callbacks::connect_line_draw(area, self_ptr, id);
    area
}
