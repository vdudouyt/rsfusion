use crate::ports::with_services;
use std::path::PathBuf;

pub fn open_file(title: &str, filter: &str) -> Option<PathBuf> {
    with_services(|s| s.open_file_dialog(title, filter))
}

pub fn save_file(title: &str, filter: &str) -> Option<PathBuf> {
    with_services(|s| s.save_file_dialog(title, filter))
}

pub fn pick_directory(title: &str) -> Option<PathBuf> {
    with_services(|s| s.pick_directory_dialog(title))
}
