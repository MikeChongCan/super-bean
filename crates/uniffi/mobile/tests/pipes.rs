#![cfg(feature = "python")]
extern crate superbean_mobile;

use superbean_plugin::{Body, File, Message, PluginState, Request};
use superbean_python::{read_packet, write_packet};
use std::{
    ffi::{CString, c_char},
    os::{fd::IntoRawFd, unix::net::UnixStream},
    path::PathBuf,
    time::Duration,
};

unsafe extern "C" {
    fn bc_serve(
        reader: i32,
        writer: i32,
        home: *const c_char,
        compat: *const c_char,
        plugins: *const c_char,
    ) -> i32;
}

#[test]
fn i3_pipe_worker_preserves_ids_and_rejects_truncated_frame() {
    let (mut tx, input) = UnixStream::pair().unwrap();
    let (mut rx, output) = UnixStream::pair().unwrap();
    rx.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let worker = std::thread::spawn(move || {
        let python = PathBuf::from(std::env::var("PYO3_PYTHON").unwrap());
        let home =
            CString::new(python.parent().unwrap().parent().unwrap().to_str().unwrap()).unwrap();
        let compat = CString::new(format!(
            "{}/../../python/compat",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        unsafe {
            bc_serve(
                input.into_raw_fd(),
                output.into_raw_fd(),
                home.as_ptr(),
                compat.as_ptr(),
                c"".as_ptr(),
            )
        }
    });
    let msg = Message {
        load: 71,
        call: 333,
        body: Body::Run(Box::new(Request {
            module: "probe".into(),
            config: None,
            files: vec![File {
                path: "probe.py".into(),
                data: b"import decimal\nassert decimal.Decimal('1.20').as_tuple().exponent == -2"
                    .to_vec(),
            }],
            state: PluginState {
                entries: vec![],
                options: Default::default(),
                diagnostics: vec![],
            },
        })),
    };
    write_packet(&mut tx, &msg).unwrap();
    let reply = read_packet(&mut rx).unwrap();
    assert_eq!((reply.load, reply.call), (71, 333));
    assert!(matches!(reply.body, Body::Success(_)), "{reply:?}");
    std::io::Write::write_all(&mut tx, &[0, 0, 0, 5, 0]).unwrap();
    drop(tx);
    assert_eq!(worker.join().unwrap(), 1);
}
