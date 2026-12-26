use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::EltId;

pub(super) unsafe fn create(self_ptr: *mut Gtk3Backend, id: EltId) -> *mut GtkWidget {
    let uri = support::cstring("#");
    let label = support::cstring("");
    let link = gtk_link_button_new_with_label(uri.as_ptr(), label.as_ptr());
    // QLabel defaults to left alignment; GtkLinkButton centres its label.
    gtk_button_set_alignment(link, 0.0, 0.5);
    callbacks::connect_activate_link(link, self_ptr, id);
    link
}
