use pyo3::prelude::*;
use std::io::{Read, Write, stdin, stdout};
use superbean_plugin::{Body, Message};
use superbean_python::{Transport, initialize, serve};

struct Pipes<R, W>(R, W);
impl<R: Read, W: Write> Transport for Pipes<R, W> {
    fn receive(&mut self) -> Result<Message, String> {
        superbean_python::read_packet(&mut self.0)
    }
    fn send(&mut self, m: &Message) -> Result<(), String> {
        superbean_python::write_packet(&mut self.1, m)
    }
}
#[cfg(unix)]
fn pipes() -> std::io::Result<Pipes<std::fs::File, std::fs::File>> {
    use std::os::fd::AsFd;
    Ok(Pipes(
        stdin().as_fd().try_clone_to_owned()?.into(),
        stdout().as_fd().try_clone_to_owned()?.into(),
    ))
}
#[cfg(windows)]
fn pipes() -> std::io::Result<Pipes<std::fs::File, std::fs::File>> {
    use std::os::windows::io::AsHandle;
    Ok(Pipes(
        stdin().as_handle().try_clone_to_owned()?.into(),
        stdout().as_handle().try_clone_to_owned()?.into(),
    ))
}
fn main() -> Result<(), String> {
    #[cfg(windows)]
    join_job().map_err(|e| e.to_string())?;
    let seed = std::env::var("SUPERBEAN_SEED")
        .ok()
        .and_then(|s| s.parse().ok());
    let mut channel = pipes().map_err(|e| e.to_string())?;
    initialize(std::env::args_os().skip(1).map(Into::into).collect(), seed)
        .map_err(|e| e.to_string())?;
    // Keep fd-level writes and plugin reads off the protocol pipes.
    Python::attach(|py| -> PyResult<()> {
        let os = py.import("os")?;
        os.call_method1("dup2", (2, 1))?;
        let null = os.call_method1("open", (os.getattr("devnull")?, os.getattr("O_RDONLY")?))?;
        os.call_method1("dup2", (&null, 0))?;
        os.call_method1("close", (null,))?;
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    // An include may add a path while Python is starting.
    if std::env::var("SUPERBEAN_LEDGER_PATHS").as_deref() == Ok("pipe") {
        let Message {
            call: 0,
            body: Body::Directory(paths),
            ..
        } = channel.receive()?
        else {
            return Err("missing ledger search paths".into());
        };
        Python::attach(|py| py.import("_superbean")?.setattr("ledger_paths", paths))
            .map_err(|e| e.to_string())?;
    }
    serve(channel)
}

// Join before CPython starts so even startup hooks cannot leave children behind.
#[cfg(windows)]
#[allow(unsafe_code)]
fn join_job() -> std::io::Result<()> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle, RawHandle};
    use std::ptr::{null, null_mut};
    #[repr(C)]
    #[derive(Default)]
    struct Limits {
        process_time: i64,
        job_time: i64,
        flags: u32,
        working_set_min: usize,
        working_set_max: usize,
        active: u32,
        affinity: usize,
        priority: u32,
        scheduling: u32,
        io: [u64; 6],
        memory: [usize; 4],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: RawHandle, name: *const u16) -> RawHandle;
        fn SetInformationJobObject(
            job: RawHandle,
            class: i32,
            info: *const Limits,
            size: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
        fn GetCurrentProcess() -> RawHandle;
    }
    let limits = Limits {
        flags: 0x2000,
        ..Default::default()
    }; // KILL_ON_JOB_CLOSE
    // The unnamed handle is non-inheritable. Windows closes it on forced exit.
    unsafe {
        let job = CreateJobObjectW(null_mut(), null());
        if job.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let owned = OwnedHandle::from_raw_handle(job);
        if SetInformationJobObject(job, 9, &limits, size_of::<Limits>() as u32) == 0
            || AssignProcessToJobObject(job, GetCurrentProcess()) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        std::mem::forget(owned);
    }
    Ok(())
}
