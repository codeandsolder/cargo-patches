#[test]
fn loads_and_resolves_libclang() {
    clang_sys::load().expect("load native libclang");
    assert!(clang_sys::is_loaded());
    let version = unsafe {
        let value = clang_sys::clang_getClangVersion();
        let text = std::ffi::CStr::from_ptr(clang_sys::clang_getCString(value))
            .to_string_lossy().into_owned();
        clang_sys::clang_disposeString(value);
        text
    };
    assert!(version.to_ascii_lowercase().contains("clang"), "{version}");
    clang_sys::unload().unwrap();
    assert!(!clang_sys::is_loaded());
}
