use super::super::ffi::*;

pub(super) unsafe fn create() -> *mut GtkWidget {
    gtk_drawing_area_new()
}
