//! Generated example entry for the legacy rsfusion Android harness.
//!
//! JNI exports and Android core-thread/environment setup live in rsfusion's
//! Android port. The generated example wrapper is included at crate root so
//! custom `crate::Type` widgets and `#[view(path)]` resolve unchanged. This
//! cdylib supplies the C `main` symbol expected by the shared Android entry.

include!(env!("RSFUSION_ANDROID_EXAMPLE_WRAPPER"));

#[export_name = "main"]
pub extern "C" fn __rsfusion_harness_main(
    _argc: std::os::raw::c_int,
    _argv: *mut *mut std::os::raw::c_char,
) -> std::os::raw::c_int {
    match rsfusion::panic_guard::catch_handler(|| {
        __rsfusion_run_example();
    }) {
        Ok(()) => 0,
        Err(err) => {
            rsfusion::ports::android::log_error(&format!("core thread panic: {err}"));
            1
        }
    }
}
