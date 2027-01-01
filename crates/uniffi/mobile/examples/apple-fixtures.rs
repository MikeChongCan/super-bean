//! Run the Apple C transport against staged device fixtures on a Mac.
extern crate superbean_mobile;
use device_fixtures::{LedgerError, PluginRunner, run_fixtures};
use std::{
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    ptr,
    sync::Arc,
};

unsafe extern "C" {
    fn bc_wait_ready() -> *const c_char;
    fn bc_prestart(
        home: *const c_char,
        compat: *const c_char,
        plugins: *const c_char,
        ms: u64,
    ) -> *const c_char;
    fn bc_send(bytes: *const u8, len: usize) -> *const c_char;
    fn bc_poll(ms: u64, bytes: *mut *mut u8, len: *mut usize) -> *const c_char;
    fn bc_free(bytes: *mut u8, len: usize);
    fn bc_end();
}
fn check(error: *const c_char) -> Result<(), LedgerError> {
    if error.is_null() {
        Ok(())
    } else {
        Err(LedgerError::Io {
            detail: unsafe { CStr::from_ptr(error) }
                .to_string_lossy()
                .into_owned(),
        })
    }
}
struct Apple(CString, CString, CString);
impl PluginRunner for Apple {
    fn prestart(&self) -> Result<(), LedgerError> {
        check(unsafe { bc_prestart(self.0.as_ptr(), self.1.as_ptr(), self.2.as_ptr(), 5000) })
    }
    fn begin_load(&self, _: Vec<String>) -> Result<(), LedgerError> {
        check(unsafe { bc_wait_ready() })
    }
    fn send(&self, frame: Vec<u8>) -> Result<(), LedgerError> {
        check(unsafe { bc_send(frame.as_ptr(), frame.len()) })
    }
    fn poll(&self, ms: u64) -> Result<Option<Vec<u8>>, LedgerError> {
        let mut ptr = ptr::null_mut();
        let mut len = 0;
        check(unsafe { bc_poll(ms, &mut ptr, &mut len) })?;
        if ptr.is_null() {
            return Ok(None);
        }
        let frame = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
        unsafe { bc_free(ptr, len) }
        Ok(Some(frame))
    }
    fn end_load(&self) -> Result<(), LedgerError> {
        unsafe { bc_end() }
        Ok(())
    }
}
fn main() {
    let root = std::env::args().nth(1).expect("staged fixture directory");
    let exe = PathBuf::from(std::env::var("PYO3_PYTHON").unwrap());
    let runner = Apple(
        CString::new(exe.parent().unwrap().parent().unwrap().to_str().unwrap()).unwrap(),
        CString::new(format!(
            "{}/../../python/compat",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
        CString::new(format!("{root}/plugins")).unwrap(),
    );
    println!("{}", run_fixtures(root, Arc::new(runner)).unwrap());
}
