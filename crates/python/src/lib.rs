//! Desktop worker and native compat package entry point.
#[cfg(not(feature = "json-worker"))]
mod native;
mod operations;
#[cfg(feature = "json-worker")]
mod runner_wire;
use pyo3::{exceptions::PyRuntimeError, prelude::*};
use std::cell::RefCell;
use superbean_plugin::{Body, Request};

#[pymodule]
fn _superbean(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(standalone, m)?)?;
    m.add_function(wrap_pyfunction!(dispatch, m)?)
}

static EMBEDDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[pyfunction]
fn standalone() -> bool {
    !EMBEDDED.load(std::sync::atomic::Ordering::Relaxed)
}

#[pyfunction]
fn dispatch(py: Python<'_>, input: &str) -> PyResult<String> {
    let input = serde_json::from_str(input).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
    let mut pending = None;
    let output = operations::dispatch(input, &mut |body| match body {
        Body::Run(req) => match invoke(py, *req) {
            Ok(state) => Ok(state),
            Err(e) if e.is_instance_of::<pyo3::exceptions::PyImportError>(py) => Ok(failure(py, e)),
            Err(e) => {
                pending = Some(e);
                Err("Python callback failed".into())
            }
        },
        other => FILES.with(|f| match &mut *f.borrow_mut() {
            Some(exchange) => exchange(other),
            None if standalone() => local_files(other),
            None => Err("No host file channel on this thread".into()),
        }),
    });
    if let Some(e) = pending {
        return Err(e);
    }
    Ok(output.map_err(PyRuntimeError::new_err)?.to_string())
}

type Exchange = Box<dyn FnMut(Body) -> Result<Body, String>>;
thread_local! {static FILES:RefCell<Option<Exchange>>=const{RefCell::new(None)};}

// A standalone extension uses the calling interpreter's filesystem.
fn local_files(body: Body) -> Result<Body, String> {
    let result = match body {
        Body::Read(path) => std::fs::read(path).map(Body::Contents),
        Body::List(path) => std::fs::read_dir(path)
            .and_then(|dir| {
                dir.map(|item| {
                    let item = item?;
                    let mut name = item.file_name().to_string_lossy().into_owned();
                    if item.file_type()?.is_dir() {
                        name.push('/')
                    }
                    Ok(name)
                })
                .collect::<std::io::Result<_>>()
            })
            .map(Body::Directory),
        _ => return Err("unexpected file operation".into()),
    };
    Ok(result.unwrap_or_else(|e| Body::FileError(e.to_string())))
}

fn invoke(py: Python<'_>, request: Request) -> PyResult<Body> {
    let modules = py.import("sys")?.getattr("modules")?;
    let module = if modules.contains("_superbean_runner")? {
        modules.get_item("_superbean_runner")?
    } else {
        PyModule::from_code(
            py,
            &std::ffi::CString::new(include_str!("runner.py"))?,
            c"runner.py",
            c"_superbean_runner",
        )?
        .into_any()
    };
    #[cfg(not(feature = "json-worker"))]
    {
        native::invoke(py, &module, request)
    }
    #[cfg(feature = "json-worker")]
    {
        let input = runner_wire::request_json(&request)
            .map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
        let output = module
            .getattr("invoke")?
            .call1((pyo3::types::PyBytes::new(py, input.as_bytes()),))?
            .extract::<String>()?;
        runner_wire::decode_reply(request.state, &output).map_err(PyRuntimeError::new_err)
    }
}

fn failure(py: Python<'_>, e: PyErr) -> Body {
    Body::Failure {
        message: format!("Error applying plugin: {e}"),
        traceback: e
            .traceback(py)
            .and_then(|t| t.format().ok())
            .unwrap_or_default(),
    }
}

mod host;
pub use host::Runner;
use std::io::{Read, Write};
use superbean_plugin::{MAX_FRAME, Message, decode, encode, encode_reply};

/// Blocking endpoint. Each call exchanges exactly one BCPL packet.
pub trait Transport {
    fn receive(&mut self) -> Result<Message, String>;
    fn send(&mut self, message: &Message) -> Result<(), String>;
}

pub fn read_packet(reader: &mut impl Read) -> Result<Message, String> {
    let mut size = [0; 4];
    reader
        .read_exact(&mut size)
        .map_err(|e| format!("worker disconnected: {e}"))?;
    let size = u32::from_be_bytes(size) as usize;
    if size > MAX_FRAME {
        return Err("oversize worker frame".into());
    }
    let mut frame = vec![0; size];
    reader.read_exact(&mut frame).map_err(|e| e.to_string())?;
    decode(&frame).map_err(|e| e.to_string())
}
pub fn write_packet(writer: &mut impl Write, message: &Message) -> Result<(), String> {
    let frame = match message.body {
        Body::Success(_) | Body::Failure { .. } => encode_reply(message),
        _ => encode(message),
    }
    .map_err(|e| e.to_string())?;
    writer
        .write_all(&(frame.len() as u32).to_be_bytes())
        .and_then(|()| writer.write_all(&frame))
        .and_then(|()| writer.flush())
        .map_err(|e| e.to_string())
}

/// Serve one load on the interpreter thread. The host owns cancellation.
pub fn serve<T: Transport + 'static>(transport: T) -> Result<(), String> {
    let endpoint = std::rc::Rc::new(RefCell::new(transport));
    loop {
        let Message { load, call, body } = endpoint.borrow_mut().receive()?;
        let Body::Run(request) = body else {
            return Err("expected Run".into());
        };
        let peer = endpoint.clone();
        FILES.with(|files| {
            *files.borrow_mut() = Some(Box::new(move |body| {
                let mut peer = peer.borrow_mut();
                peer.send(&Message { load, call, body })?;
                let response = peer.receive()?;
                if (response.load, response.call) != (load, call) {
                    return Err("invalid host reply".into());
                }
                Ok(response.body)
            }))
        });
        let body = Python::attach(|py| invoke(py, *request).unwrap_or_else(|e| failure(py, e)));
        FILES.with(|files| files.take());
        endpoint.borrow_mut().send(&Message { load, call, body })?;
    }
}

/// Initialize CPython once in a dedicated desktop process.
pub fn initialize(paths: Vec<std::path::PathBuf>, seed: Option<u64>) -> PyResult<()> {
    EMBEDDED.store(true, std::sync::atomic::Ordering::Relaxed);
    pyo3::append_to_inittab!(_superbean);
    Python::initialize();
    Python::attach(|py| {
        let sys = py.import("sys")?;
        let path = sys.getattr("path")?;
        let compat = std::env::var_os("SUPERBEAN_COMPAT")
            .unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/compat").into());
        let os = py.import("os")?;
        path.call_method1("insert", (0, os.call_method1("fsdecode", (compat,))?))?;
        py.import("beancount._codec")?;
        py.import("beancount.loader")?;
        for dir in paths {
            path.call_method1("append", (os.call_method1("fsdecode", (dir,))?,))?;
        }
        if let Some(seed) = seed {
            py.import("random")?.call_method1("seed", (seed,))?;
        }
        Ok(())
    })
}

/// Register the compat bridge before the mobile host initializes isolated CPython.
pub fn register_mobile() {
    EMBEDDED.store(true, std::sync::atomic::Ordering::Relaxed);
    pyo3::append_to_inittab!(_superbean);
}
