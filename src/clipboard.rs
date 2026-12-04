use crate::ports::with_services;

pub fn set_text(text: &str) {
    with_services(|s| s.set_clipboard_text(text));
}
