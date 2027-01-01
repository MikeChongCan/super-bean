use super::{read_packet, write_packet};
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};
use superbean_plugin::{Body, Message, PluginRunner};

enum Watch {
    Start(Instant),
    Idle,
    Stop,
}

struct Process {
    watch: Sender<Watch>,
    supervisor: Option<std::thread::JoinHandle<()>>,
    input: Sender<Message>,
    replies: Arc<Mutex<Receiver<Result<Message, String>>>>,
    load: u64,
    fresh: bool,
}
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.watch.send(Watch::Stop);
        if let Some(handle) = self.supervisor.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Default)]
struct Session {
    process: Option<Process>,
    startup_error: Option<String>,
    paths: Vec<String>,
    active: Option<(u64, u64, Instant)>,
}
/// Desktop worker configuration and a transport for direct single-worker use.
/// Engine loads get their own process and share the captured output.
pub struct Runner {
    executable: PathBuf,
    paths: Vec<PathBuf>,
    timeout: Duration,
    seed: Option<u64>,
    session: Mutex<Session>,
    output: Arc<Mutex<Vec<u8>>>,
}
impl Runner {
    pub fn new(executable: impl Into<PathBuf>, paths: Vec<PathBuf>, timeout: Duration) -> Self {
        Self {
            executable: executable.into(),
            paths,
            timeout,
            seed: None,
            session: Mutex::default(),
            output: Arc::default(),
        }
    }
    /// Match the baseline generator's seed in differential tests.
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }
    /// Combined stdout and stderr, limited to the first MiB between reads.
    pub fn take_output(&self) -> Vec<u8> {
        std::mem::take(&mut *self.output.lock().unwrap())
    }
    fn spawn(&self, load: u64) -> Result<Process, String> {
        let mut cmd = Command::new(&self.executable);
        cmd.args(&self.paths)
            .env("SUPERBEAN_LEDGER_PATHS", "pipe")
            .env_remove("PYTHONPATH")
            .env_remove("SUPERBEAN_SEED")
            .env(
                "PYTHONHOME",
                std::env::var_os("SUPERBEAN_PYTHON_HOME")
                    .unwrap_or_else(|| env!("BC_PYTHON_HOME").into()),
            )
            .env("PYTHONNOUSERSITE", "1")
            .env("PYTHONSAFEPATH", "1")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(root) = self
            .executable
            .parent()
            .filter(|p| p.join("superbean.version").is_file())
        {
            cmd.env("PYTHONHOME", root.join("python"))
                .env("SUPERBEAN_COMPAT", root.join("compat"));
        }
        if let Some(seed) = self.seed {
            cmd.env("SUPERBEAN_SEED", seed.to_string());
        }
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let (tx, replies) = mpsc::channel();
        let (input, rx) = mpsc::channel();
        let errors = tx.clone();
        std::thread::spawn(move || {
            for message in rx {
                if let Err(e) = write_packet(&mut stdin, &message) {
                    let _ = errors.send(Err(e));
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            loop {
                let result = read_packet(&mut stdout);
                let done = result.is_err();
                if tx.send(result).is_err() || done {
                    break;
                }
            }
        });
        let output = self.output.clone();
        std::thread::spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(n) = stderr.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut out = output.lock().unwrap();
                let count = n.min((1 << 20) - out.len());
                out.extend_from_slice(&buf[..count]);
            }
        });
        let (watch, control) = mpsc::channel::<Watch>();
        let limit = self.timeout;
        let supervisor = std::thread::spawn(move || {
            let mut active: Option<Instant> = None;
            loop {
                let next = match active {
                    Some(start) => control
                        .recv_timeout(limit.saturating_sub(start.elapsed()))
                        .ok(),
                    None => control.recv().ok(),
                };
                active = match next {
                    Some(Watch::Start(start)) => Some(start),
                    Some(Watch::Idle) => None,
                    Some(Watch::Stop) | None => break,
                };
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        Ok(Process {
            watch,
            supervisor: Some(supervisor),
            input,
            replies: Arc::new(Mutex::new(replies)),
            load,
            fresh: true,
        })
    }
}
impl PluginRunner for Runner {
    fn for_load(&self) -> Option<Box<dyn PluginRunner + '_>> {
        Some(Box::new(Self {
            executable: self.executable.clone(),
            paths: self.paths.clone(),
            timeout: self.timeout,
            seed: self.seed,
            session: Mutex::default(),
            output: self.output.clone(),
        }))
    }
    fn prestart(&self, load: u64) -> bool {
        let mut session = self.session.lock().unwrap();
        match self.spawn(load) {
            Ok(process) => session.process = Some(process),
            Err(error) => session.startup_error = Some(error),
        }
        true
    }
    fn begin_load(&self, paths: &std::collections::BTreeSet<String>) {
        #[cfg(not(windows))]
        let paths = paths.iter().cloned().collect();
        #[cfg(windows)]
        let paths: Vec<_> = paths
            .iter()
            .map(|path| {
                if let Some(unc) = path.strip_prefix("/UNC/") {
                    format!(r"\\{}", unc.replace('/', "\\"))
                } else if path.as_bytes().get(2) == Some(&b':') && path.starts_with('/') {
                    path[1..].replace('/', "\\")
                } else {
                    path.clone()
                }
            })
            .collect();
        self.session.lock().unwrap().paths = paths;
    }
    fn end_load(&self) {
        *self.session.lock().unwrap() = Session::default();
    }
    fn send(&self, mut message: Message) -> Result<(), String> {
        let mut s = self.session.lock().unwrap();
        let id = (message.load, message.call);
        match &mut message.body {
            Body::Run(request) => {
                if s.active.is_some() {
                    return Err("another plugin is running".into());
                }
                if let Some(error) = s.startup_error.take() {
                    return Err(error);
                }
                if s.process.as_ref().is_none_or(|p| p.load != id.0) {
                    s.process = None;
                    s.process = Some(self.spawn(id.0)?);
                }
                let process = s.process.as_ref().unwrap();
                if process.fresh {
                    request.state.freeze();
                    process
                        .input
                        .send(Message {
                            load: id.0,
                            call: 0,
                            body: Body::Directory(s.paths.clone()),
                        })
                        .map_err(|_| "worker input closed")?;
                    s.process.as_mut().unwrap().fresh = false;
                }
                let start = Instant::now();
                s.active = Some((id.0, id.1, start));
                let _ = s.process.as_ref().unwrap().watch.send(Watch::Start(start));
            }
            Body::Cancel | Body::FileError(_) | Body::Contents(_) | Body::Directory(_) => {
                if s.active.map(|(l, c, _)| (l, c)) != Some(id) {
                    return Err("inactive plugin call".into());
                }
                if matches!(message.body, Body::Cancel) {
                    s.active = None;
                    s.process = None;
                    return Ok(());
                }
            }
            _ => return Err("invalid host message".into()),
        }
        if s.process.as_ref().unwrap().input.send(message).is_err() {
            s.process = None;
            s.active = None;
            return Err("worker input closed".into());
        }
        Ok(())
    }
    fn poll(&self, timeout: Duration) -> Result<Option<Message>, String> {
        let s = self.session.lock().unwrap();
        let (load, call, start) = s.active.ok_or("no active plugin")?;
        let remain = self.timeout.saturating_sub(start.elapsed());
        let replies = s.process.as_ref().unwrap().replies.clone();
        drop(s);
        let result = replies.lock().unwrap().recv_timeout(timeout.min(remain));
        let mut s = self.session.lock().unwrap();
        if s.active != Some((load, call, start)) {
            return Err("plugin cancelled".into());
        }
        let reason = match result {
            Ok(Ok(message))
                if (message.load, message.call) == (load, call)
                    && start.elapsed() <= self.timeout =>
            {
                match &message.body {
                    Body::Success(_) | Body::Failure { .. } => {
                        s.active = None;
                        let _ = s.process.as_ref().unwrap().watch.send(Watch::Idle);
                    }
                    Body::Read(_) | Body::List(_) => {}
                    _ => {
                        *s = Session::default();
                        return Err("invalid worker response".into());
                    }
                }
                return Ok(Some(message));
            }
            _ if start.elapsed() >= self.timeout => "Python plugin timed out".into(),
            Ok(Err(error)) => error,
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
            _ => "invalid or missing worker response".into(),
        };
        s.process = None;
        s.active = None;
        Err(reason)
    }
}
