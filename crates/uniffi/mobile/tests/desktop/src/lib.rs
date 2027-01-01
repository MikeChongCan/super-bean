#[test]
fn b5_round_trip_and_reject_bad_version() {
    let run = initialize(&std::env::var("SPIKE_HOME").unwrap());
    assert_eq!(call(&run, &records(0)).unwrap(), records(1));
    let mut bad = records(0);
    bad[0] = 0;
    assert!(call(&run, &bad).is_err());
    println!("{}", trace_checks(&run));
}

use pyo3::{ffi, prelude::*, types::PyBytes};
use std::{
    ffi::{CStr, CString},
    time::Instant,
};

pub fn initialize(home: &str) -> Py<PyAny> {
    let home = CString::new(home).unwrap();
    unsafe {
        let cfg = ffi::PyInitConfig_Create();
        assert!(!cfg.is_null());
        if ffi::PyInitConfig_SetStr(cfg, c"home".as_ptr(), home.as_ptr()) < 0
            || ffi::PyInitConfig_SetInt(cfg, c"write_bytecode".as_ptr(), 0) < 0
            || ffi::Py_InitializeFromInitConfig(cfg) < 0
        {
            let mut msg = std::ptr::null();
            ffi::PyInitConfig_GetError(cfg, &mut msg);
            assert!(!msg.is_null());
            panic!("{:?}", CStr::from_ptr(msg))
        }
        ffi::PyInitConfig_Free(cfg);
        ffi::PyEval_SaveThread();
    }
    Python::attach(|py| {
        let source = CString::new(include_str!("plugin.py")).unwrap();
        PyModule::from_code(py, &source, c"plugin.py", c"spike_plugin")
            .unwrap()
            .getattr("run")
            .unwrap()
            .unbind()
    })
}

pub fn call(run: &Py<PyAny>, bytes: &[u8]) -> PyResult<Vec<u8>> {
    Python::attach(|py| run.bind(py).call1((PyBytes::new(py, bytes),))?.extract())
}

pub fn records(delta: u32) -> Vec<u8> {
    let mut buf = vec![1];
    for i in 0..10000u32 {
        buf.extend((i + delta).to_le_bytes());
        buf.extend((730000 + i).to_le_bytes());
        buf.extend(format!("{i:5}.00").as_bytes());
        buf.push(0);
    }
    buf
}

pub fn peak() -> i64 {
    unsafe {
        let mut usage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut usage), 0);
        usage.ru_maxrss * if cfg!(target_os = "android") { 1024 } else { 1 }
    }
}

pub fn check(mut exchange: impl FnMut(&[u8]) -> Vec<u8>) -> String {
    let expected = records(1);
    let mut times = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        let out = exchange(&records(0));
        assert!(out == expected, "wrong plugin output");
        times.push(t.elapsed().as_micros());
    }
    times.sort();
    format!("p95_us={} sorted_us={times:?}", times[18])
}

pub fn trace_checks(run: &Py<PyAny>) -> String {
    let mut result = String::new();
    for kind in ["pure", "native"] {
        let elapsed = String::from_utf8(call(run, kind.as_bytes()).unwrap()).unwrap();
        assert!(elapsed.parse::<u64>().unwrap() >= if kind == "native" { 600 } else { 100 });
        assert!(call(run, &records(0)).unwrap() == records(1));
        result.push_str(&format!(" {kind}_ms={elapsed} reload=ok"));
    }
    result
}

use std::{
    io::{Read, Write},
    os::fd::AsRawFd,
};
pub fn send(mut out: impl Write, data: &[u8]) {
    out.write_all(&(data.len() as u32).to_le_bytes()).unwrap();
    out.write_all(data).unwrap();
    out.flush().unwrap();
}
pub fn receive(mut input: impl Read) -> Vec<u8> {
    let mut size = [0; 4];
    input.read_exact(&mut size).unwrap();
    let n = u32::from_le_bytes(size);
    assert!(n <= 200000);
    let mut data = vec![0; n as usize];
    input.read_exact(&mut data).unwrap();
    data
}

pub fn serve(home: &str, mut input: impl Read, mut output: impl Write + AsRawFd) {
    let run = initialize(home);
    send(&mut output, b"ready");
    loop {
        let mut data = receive(&mut input);
        if data == b"exit" {
            return;
        }
        if data == b"spin" {
            data.extend(output.as_raw_fd().to_string().as_bytes());
        }
        let out = if data == b"rss" {
            peak().to_string().into_bytes()
        } else {
            call(&run, &data).unwrap()
        };
        send(&mut output, &out);
    }
}
