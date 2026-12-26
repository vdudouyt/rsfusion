use super::super::ffi::*;

pub(super) unsafe fn create() -> *mut GtkWidget {
    // Logical containers do not own their children in the flat native
    // hierarchy; this native placeholder only receives the container's own
    // layout rectangle (transparent, no children).
    gtk_drawing_area_new()
}
