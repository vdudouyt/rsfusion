extern "C" {
    // C++ global operator new / operator delete — used for child objects
    // so that Qt's `delete` in parent destructors is properly matched.
    #[link_name = "_Znwm"]
    pub fn cpp_operator_new(size: usize) -> *mut u8;
    #[link_name = "_ZdlPv"]
    pub fn cpp_operator_delete(ptr: *mut u8);
}
