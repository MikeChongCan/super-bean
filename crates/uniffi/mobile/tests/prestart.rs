#![cfg(feature = "python")]
extern crate superbean_mobile;

use std::{
    ffi::{CString, c_char},
    path::PathBuf,
};

unsafe extern "C" {
    fn bc_prestart(
        home: *const c_char,
        compat: *const c_char,
        plugins: *const c_char,
        ms: u64,
    ) -> *const c_char;
    fn bc_wait_ready() -> *const c_char;
    fn bc_end();
}

#[test]
fn safe_7_release_early_worker_when_no_plugin_runs() {
    let python = PathBuf::from(std::env::var("PYO3_PYTHON").unwrap());
    let home = CString::new(python.parent().unwrap().parent().unwrap().to_str().unwrap()).unwrap();
    let compat = CString::new(format!(
        "{}/../../python/compat",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let reserve = || unsafe { bc_prestart(home.as_ptr(), compat.as_ptr(), c"".as_ptr(), 1000) };
    assert!(reserve().is_null());
    assert!(!reserve().is_null());
    unsafe { bc_end() };
    assert!(reserve().is_null());
    unsafe {
        assert!(bc_wait_ready().is_null());
        assert!(!bc_wait_ready().is_null());
        bc_end();
    }
}
