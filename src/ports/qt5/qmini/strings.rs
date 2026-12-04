use std::ffi::c_void;
use std::os::raw::{c_char, c_int};

/// QString is 8 bytes: a single pointer to QStringData (QTypedArrayData<ushort>).
#[repr(C)]
pub struct QString {
    pub d: *mut c_void,
}

// --- Helper functions ---

impl QString {
    /// Create a QString from a Rust &str.
    pub fn from_str(s: &str) -> QString {
        unsafe {
            let mut qs = std::mem::MaybeUninit::<QString>::uninit();
            QString_fromUtf8(
                qs.as_mut_ptr(),
                s.as_ptr() as *const c_char,
                s.len() as c_int,
            );
            qs.assume_init()
        }
    }

    /// Read the UTF-16 content and convert to a Rust String.
    pub unsafe fn to_string_lossy(&self) -> String {
        if self.d.is_null() {
            return String::new();
        }
        let data = self.d as *const u8;
        // QArrayData layout (64-bit): ref(4) + size(4) + alloc(4) + pad(4) + offset(8)
        let size = *(data.add(4) as *const i32);
        if size <= 0 {
            return String::new();
        }
        let str_offset = *(data.add(16) as *const isize);
        let utf16_ptr = (data as *const u8).offset(str_offset) as *const u16;
        let utf16_slice = std::slice::from_raw_parts(utf16_ptr, size as usize);
        String::from_utf16_lossy(utf16_slice)
    }
}

impl Drop for QString {
    fn drop(&mut self) {
        unsafe {
            if !self.d.is_null() {
                let ref_ptr = self.d as *mut i32;
                let ref_count = *ref_ptr;
                // ref_count == -1 means static/immortal (e.g. shared_null);
                // never decrement or deallocate those.
                if ref_count >= 0 {
                    let new_ref = ref_count - 1;
                    *ref_ptr = new_ref;
                    if new_ref <= 0 {
                        QArrayData_deallocate(self.d, 2, 2);
                    }
                }
            }
        }
    }
}
extern "C" {

    // QString::fromUtf8_helper — static method that returns QString by value.
    // In the Itanium C++ ABI, non-trivially-destructible types are returned via
    // a hidden first pointer parameter (sret). We model this explicitly.
    #[link_name = "_ZN7QString15fromUtf8_helperEPKci"]
    pub fn QString_fromUtf8(ret: *mut QString, data: *const c_char, size: c_int);

    // QArrayData::deallocate — for freeing QStrings
    #[link_name = "_ZN10QArrayData10deallocateEPS_mm"]
    pub fn QArrayData_deallocate(data: *mut c_void, obj_size: usize, alignment: usize);
}
