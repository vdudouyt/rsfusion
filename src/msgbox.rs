use crate::ports::{MsgBoxKind, with_services};

pub fn show(kind: MsgBoxKind, title: &str, msg: &str) {
    with_services(|s| s.msgbox(kind, title, msg));
}

pub fn confirm(title: &str, msg: &str) -> bool {
    with_services(|s| s.confirm(title, msg))
}

#[macro_export]
macro_rules! msgbox_error {
    ($($arg:tt)*) => {
        $crate::msgbox::show($crate::ports::MsgBoxKind::Error, "Error", &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! msgbox_warning {
    ($($arg:tt)*) => {
        $crate::msgbox::show($crate::ports::MsgBoxKind::Warning, "Warning", &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! msgbox_info {
    ($($arg:tt)*) => {
        $crate::msgbox::show($crate::ports::MsgBoxKind::Info, "Info", &format!($($arg)*))
    };
}

#[macro_export]
macro_rules! msgbox_confirm {
    ($title:expr, $msg:expr) => {
        $crate::msgbox::confirm($title, $msg)
    };
}
