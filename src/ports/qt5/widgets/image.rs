use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;
use std::mem::MaybeUninit;

pub(super) unsafe fn create(backend: &mut Qt5Backend, native_parent: *mut QWidget) -> *mut c_void {
    let empty = QString::from_str("");
    let label = backend.alloc_child::<QLabel>();
    QLabel_init(label, &empty, native_parent, 0);
    label as *mut c_void
}

pub(crate) unsafe fn apply(
    backend: &mut Qt5Backend,
    id: EltId,
    widget: *mut c_void,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let (PropKind::Text, PropValue::Text(name)) = (prop, value) else {
        return false;
    };
    backend.texts.insert(id, name.clone());
    let label = widget as *mut QLabel;
    if let Some(bytes) = crate::icon::icon_bytes(name) {
        if let Some(mut pixmap) = pixmap_from_image_bytes(bytes) {
            QLabel_setPixmap(label, &pixmap);
            QPixmap_destroy(&mut pixmap);
            return true;
        }
    }
    // No embedded bytes under this name: show the text, matching the AppKit and
    // Win32 fallback.
    let text = QString::from_str(name);
    QLabel_setText(label, &text);
    true
}

unsafe fn pixmap_from_image_bytes(bytes: &[u8]) -> Option<QPixmap> {
    if bytes.is_empty() || bytes.len() > std::os::raw::c_int::MAX as usize {
        return None;
    }
    let mut image = MaybeUninit::<QImage>::uninit();
    QImage_fromData(
        image.as_mut_ptr(),
        bytes.as_ptr(),
        bytes.len() as std::os::raw::c_int,
        std::ptr::null(),
    );
    let mut image = image.assume_init();
    let mut pixmap = MaybeUninit::<QPixmap>::uninit();
    QPixmap_fromImage(pixmap.as_mut_ptr(), &image, 0);
    let pixmap = pixmap.assume_init();
    QImage_destroy(&mut image);
    Some(pixmap)
}
