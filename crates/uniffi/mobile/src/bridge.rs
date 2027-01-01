use super::*;

thread_local! {static LAST:RefCell<CString>=RefCell::default();}
fn status(f: impl FnOnce() -> Result<(), String>) -> *const c_char {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err("worker panic".into()))
    {
        Ok(()) => ptr::null(),
        Err(e) => LAST.with(|s| {
            let mut slot = s.borrow_mut();
            *slot = CString::new(e.replace('\0', " ")).unwrap();
            slot.as_ptr()
        }),
    }
}
unsafe fn string(p: *const c_char) -> Result<String, String> {
    if p.is_null() {
        return Err("missing path".into());
    }
    unsafe { CStr::from_ptr(p) }
        .to_str()
        .map(str::to_owned)
        .map_err(|e| e.to_string())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn bc_prestart(
    home: *const c_char,
    compat: *const c_char,
    plugins: *const c_char,
    ms: u64,
) -> *const c_char {
    status(|| unsafe { prestart(string(home)?, string(compat)?, string(plugins)?, ms) })
}
#[unsafe(no_mangle)]
extern "C" fn bc_wait_ready() -> *const c_char {
    status(wait_ready)
}
#[unsafe(no_mangle)]
unsafe extern "C" fn bc_begin(
    home: *const c_char,
    compat: *const c_char,
    plugins: *const c_char,
    ms: u64,
) -> *const c_char {
    status(|| unsafe { begin(string(home)?, string(compat)?, string(plugins)?, ms) })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn bc_send(bytes: *const u8, len: usize) -> *const c_char {
    status(|| {
        if bytes.is_null() || len > superbean_plugin::MAX_FRAME {
            return Err("invalid frame".into());
        }
        send(unsafe { std::slice::from_raw_parts(bytes, len) })
    })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn bc_poll(ms: u64, bytes: *mut *mut u8, len: *mut usize) -> *const c_char {
    status(|| unsafe {
        if bytes.is_null() || len.is_null() {
            return Err("missing output pointer".into());
        }
        *bytes = ptr::null_mut();
        *len = 0;
        if let Some(frame) = poll(ms)? {
            *len = frame.len();
            *bytes = Box::into_raw(frame.into_boxed_slice()).cast();
        }
        Ok(())
    })
}
#[unsafe(no_mangle)]
unsafe extern "C" fn bc_free(bytes: *mut u8, len: usize) {
    if !bytes.is_null() {
        unsafe { drop(Box::from_raw(ptr::slice_from_raw_parts_mut(bytes, len))) }
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn bc_serve(
    reader: i32,
    writer: i32,
    home: *const c_char,
    compat: *const c_char,
    plugins: *const c_char,
) -> i32 {
    let err = status(|| unsafe {
        let pipes = Pipes(File::from_raw_fd(reader), File::from_raw_fd(writer));
        let session = initialize(&string(home)?, &string(compat)?)?;
        reset(&session, Some(&string(plugins)?))?;
        serve(pipes)
    });
    if err.is_null() { 0 } else { 1 }
}
