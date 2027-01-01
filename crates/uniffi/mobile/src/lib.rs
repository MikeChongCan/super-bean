#![cfg(feature = "python")]
#[cfg(all(
    target_vendor = "apple",
    feature = "apple-core",
    not(feature = "fixtures")
))]
extern crate superbean_uniffi;
#[cfg(all(target_vendor = "apple", feature = "fixtures"))]
extern crate device_fixtures;

use superbean_plugin::{Body, Message, decode};
use superbean_python::{Transport, read_packet, serve, write_packet};
use pyo3::{ffi, prelude::*};
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_char},
    fs::File,
    os::fd::FromRawFd,
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

// HOST permits one load at a time. Its mutex is held during shutdown, so
// the trace hook must be able to observe cancellation without taking it.
static CANCELLED: AtomicBool = AtomicBool::new(false);
thread_local! { static DEADLINE: Cell<Instant> = Cell::new(Instant::now()); }

#[pyfunction]
fn expired() -> bool {
    CANCELLED.load(Ordering::Relaxed) || DEADLINE.with(|at| Instant::now() >= at.get())
}

fn initialize(home: &str, compat: &str) -> Result<Py<PyModule>, String> {
    #[cfg(all(feature = "fixtures", target_os = "macos"))]
    let hash_seed = std::env::var("PYTHONHASHSEED")
        .ok()
        .filter(|v| v != "random")
        .map(|v| v.parse::<u32>().map_err(|e| e.to_string()))
        .transpose()?;
    let home = CString::new(home).map_err(|e| e.to_string())?;
    // The worker is the sole owner of CPython startup and never finalizes it.
    unsafe {
        if ffi::Py_IsInitialized() != 0 {
            return Err("Python already initialized".into());
        }
        superbean_python::register_mobile();
        let cfg = ffi::PyInitConfig_Create();
        if cfg.is_null() {
            return Err("cannot allocate Python config".into());
        }
        // Isolated CPython ignores PYTHONHASHSEED, including in the Mac QA executable.
        #[cfg(all(feature = "fixtures", target_os = "macos"))]
        if let Some(seed) = hash_seed
            && (ffi::PyInitConfig_SetInt(cfg, c"use_hash_seed".as_ptr(), 1) < 0
                || ffi::PyInitConfig_SetInt(cfg, c"hash_seed".as_ptr(), seed.into()) < 0)
        {
            ffi::PyInitConfig_Free(cfg);
            return Err("cannot configure fixture hash seed".into());
        }
        let failed = ffi::PyInitConfig_SetStr(cfg, c"home".as_ptr(), home.as_ptr()) < 0
            || ffi::PyInitConfig_SetInt(cfg, c"write_bytecode".as_ptr(), 0) < 0
            || ffi::Py_InitializeFromInitConfig(cfg) < 0;
        if failed {
            let mut msg = ptr::null();
            ffi::PyInitConfig_GetError(cfg, &mut msg);
            let detail = if msg.is_null() {
                "Python initialization failed".into()
            } else {
                CStr::from_ptr(msg).to_string_lossy().into_owned()
            };
            ffi::PyInitConfig_Free(cfg);
            return Err(detail);
        }
        ffi::PyInitConfig_Free(cfg);
        ffi::PyEval_SaveThread();
    }
    Python::attach(|py| -> PyResult<_> {
        py.import("sys")?
            .getattr("path")?
            .call_method1("insert", (0, compat))?;
        #[cfg(target_os = "android")]
        py.import("_decimal")?;
        let source = CString::new(include_str!("session.py"))?;
        let session = PyModule::from_code(py, &source, c"session.py", c"_bc_session")?;
        session.add_function(wrap_pyfunction!(expired, &session)?)?;
        Ok(session.unbind())
    })
    .map_err(|e| e.to_string())
}

fn reset(session: &Py<PyModule>, plugins: Option<&str>) -> Result<(), String> {
    Python::attach(|py| -> PyResult<_> {
        session.call_method1(py, "reset", (plugins,))?;
        #[cfg(feature = "fixtures")]
        py.import("random")?.call_method1("seed", (1,))?;
        Ok(())
    })
    .map_err(|e| e.to_string())
}
struct Pipes(File, File);
impl Transport for Pipes {
    fn receive(&mut self) -> Result<Message, String> {
        read_packet(&mut self.0)
    }
    fn send(&mut self, msg: &Message) -> Result<(), String> {
        write_packet(&mut self.1, msg)
    }
}

struct ThreadEndpoint {
    input: Receiver<(Message, Instant)>,
    output: Sender<Message>,
}
impl Transport for ThreadEndpoint {
    fn receive(&mut self) -> Result<Message, String> {
        let (msg, deadline) = self.input.recv().map_err(|e| e.to_string())?;
        if matches!(msg.body, Body::Run(_)) {
            DEADLINE.with(|at| at.set(deadline));
            Python::attach(|py| py.import("_bc_session")?.call_method0("arm").map(drop))
                .map_err(|e| e.to_string())?;
        }
        Ok(msg)
    }
    fn send(&mut self, msg: &Message) -> Result<(), String> {
        if matches!(msg.body, Body::Success(_) | Body::Failure { .. }) {
            Python::attach(|py| {
                py.import("sys")?
                    .call_method1("settrace", (py.None(),))
                    .map(drop)
            })
            .map_err(|e| e.to_string())?;
        }
        self.output.send(msg.clone()).map_err(|e| e.to_string())
    }
}
struct Job {
    plugins: String,
    endpoint: ThreadEndpoint,
    ready: Sender<Result<(), String>>,
    stopped: Sender<()>,
    done: Sender<Result<(), String>>,
}

fn worker(home: String, compat: String, jobs: Receiver<Job>) {
    let session = initialize(&home, &compat);
    for job in jobs {
        let ready = session
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|s| reset(s, Some(&job.plugins)));
        let ok = ready.is_ok();
        if job.ready.send(ready).is_err() || !ok {
            break;
        }
        let _ = serve(job.endpoint);
        let _ = job.stopped.send(());
        let _ = job.done.send(reset(session.as_ref().unwrap(), None));
    }
}
struct Load {
    ready: Option<Receiver<Result<(), String>>>,
    input: Sender<(Message, Instant)>,
    output: Receiver<Message>,
    stopped: Receiver<()>,
    done: Receiver<Result<(), String>>,
    limit: Duration,
    deadline: Option<Instant>,
}
struct Host {
    jobs: Option<Sender<Job>>,
    active: Option<Load>,
    disabled: bool,
}
static HOST: Mutex<Host> = Mutex::new(Host {
    jobs: None,
    active: None,
    disabled: false,
});
const DISABLED: &str = "Python disabled until restart";
const READY_TIMEOUT: Duration = Duration::from_secs(10);
const GRACE: Duration = Duration::from_millis(100);

fn begin(home: String, compat: String, plugins: String, ms: u64) -> Result<(), String> {
    prestart(home, compat, plugins, ms)?;
    wait_ready()
}

fn prestart(home: String, compat: String, plugins: String, ms: u64) -> Result<(), String> {
    let mut host = HOST.lock().unwrap();
    if host.disabled {
        return Err(DISABLED.into());
    }
    if host.active.is_some() {
        return Err("Python already in use".into());
    }
    if ms == 0 || ms > 86400000 {
        return Err("invalid deadline".into());
    }
    if host.jobs.is_none() {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("superbean-python".into())
            .stack_size(8 << 20)
            .spawn(move || worker(home, compat, rx))
            .map_err(|e| e.to_string())?;
        host.jobs = Some(tx);
    }
    let (input, rx) = mpsc::channel();
    let (tx, output) = mpsc::channel();
    let (ready, started) = mpsc::channel();
    let (halt, stopped) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let job = Job {
        plugins,
        endpoint: ThreadEndpoint {
            input: rx,
            output: tx,
        },
        ready,
        stopped: halt,
        done: finished,
    };
    host.jobs
        .as_ref()
        .unwrap()
        .send(job)
        .map_err(|_| DISABLED.to_string())?;
    CANCELLED.store(false, Ordering::Relaxed);
    host.active = Some(Load {
        ready: Some(started),
        input,
        output,
        stopped,
        done,
        limit: Duration::from_millis(ms),
        deadline: None,
    });
    Ok(())
}
fn wait_ready() -> Result<(), String> {
    let mut host = HOST.lock().unwrap();
    let load = host.active.as_mut().ok_or("no active load")?;
    let started = load.ready.take().ok_or("worker already started")?;
    if let Err(e) = started
        .recv_timeout(READY_TIMEOUT)
        .map_err(|e| e.to_string())
        .and_then(|r| r)
    {
        host.active = None;
        host.disabled = true;
        return Err(e);
    }
    Ok(())
}

fn send(bytes: &[u8]) -> Result<(), String> {
    let msg = decode(bytes).map_err(|e| e.to_string())?;
    let mut host = HOST.lock().unwrap();
    let load = host.active.as_mut().ok_or("no active load")?;
    if load.ready.is_some() {
        return Err("worker startup pending".into());
    }
    if matches!(msg.body, Body::Cancel) {
        CANCELLED.store(true, Ordering::Relaxed);
    }
    if matches!(msg.body, Body::Run(_)) {
        if load.deadline.is_some() {
            return Err("prior plugin still pending".into());
        }
        load.deadline = Some(Instant::now() + load.limit);
    }
    load.input
        .send((msg, load.deadline.ok_or("no active plugin")?))
        .map_err(|e| e.to_string())
}
fn poll(ms: u64) -> Result<Option<Vec<u8>>, String> {
    let mut host = HOST.lock().unwrap();
    let load = host.active.as_mut().ok_or("no active load")?;
    let deadline = load.deadline.ok_or("no active plugin")?;
    let wait = Duration::from_millis(ms).min(deadline.saturating_duration_since(Instant::now()));
    let reply = load.output.recv_timeout(wait);
    if Instant::now() >= deadline {
        return Err("Python plugin deadline exceeded".into());
    }
    match reply {
        Ok(msg) => {
            if matches!(msg.body, Body::Success(_) | Body::Failure { .. }) {
                load.deadline = None
            }
            superbean_plugin::encode_reply(&msg)
                .map(Some)
                .map_err(|e| e.to_string())
        }
        Err(RecvTimeoutError::Timeout) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bc_end() {
    let mut host = HOST.lock().unwrap();
    if let Some(load) = host.active.take() {
        drop(load.input);
        // Only an outstanding Run can still be executing plugin code. Completed
        // loads reset the interpreter under the same budget as startup.
        let timeout = if load.deadline.is_some() {
            GRACE
        } else {
            READY_TIMEOUT
        };
        if load.stopped.recv_timeout(timeout).is_err()
            || !matches!(load.done.recv_timeout(READY_TIMEOUT), Ok(Ok(())))
        {
            host.disabled = true
        }
    }
}
mod bridge;
