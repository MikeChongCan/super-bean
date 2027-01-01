//! Includes, options, pipeline and validation.
mod files;
pub mod ops;
mod options;
pub mod pipeline;
pub mod plugins;
mod provenance;
pub use files::*;
pub use options::{long_string_option, validate_accounts};
use plugins::Plugin;
pub use provenance::SourceDirective;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use superbean_booking::{
    prices::PriceMap,
    realization::{self, RealAccount},
};
pub use superbean_plugin::PluginRunner;
use superbean_plugin::{Body, Message, PluginState};
use superbean_types::*;
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);
impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed)
    }
    pub fn check(&self) -> Result<(), Failure> {
        if self.0.load(Ordering::Relaxed) {
            Err(Failure::Cancelled)
        } else {
            Ok(())
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Cancelled,
    Limit,
    WrongAnswer,
    Decimal(DecimalError),
}
impl From<DecimalError> for Failure {
    fn from(e: DecimalError) -> Self {
        Self::Decimal(e)
    }
}
pub struct Request {
    pub file: String,
    pub roots: Vec<String>,
    pub load_id: u64,
    /// Start a Python worker before the first file read, even before plugin discovery.
    pub prestart_python: bool,
    require_validation: bool,
    pub plugin_files: Vec<superbean_plugin::File>,
    pub cancel: Cancel,
    pub max_files: usize,
    pub max_bytes: usize,
    pub max_directories: usize,
}
impl Request {
    pub fn new(
        file: impl Into<String>,
        roots: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            file: file.into(),
            roots: roots.into_iter().map(Into::into).collect(),
            load_id: superbean_plugin::next_load_id(),
            prestart_python: false,
            require_validation: false,
            plugin_files: vec![],
            cancel: Cancel::default(),
            max_files: 10000,
            max_bytes: 512 * 1024 * 1024,
            max_directories: 10000,
        }
    }

    /// Require the default documents, pad and balance stages even for a raw ledger.
    /// Native plugins can run. Plugins that require Python produce diagnostics.
    #[must_use]
    pub fn with_required_validation(mut self) -> Self {
        self.require_validation = true;
        self
    }
}
#[derive(Debug, Clone)]
pub struct Snapshot(Arc<SnapshotData>);
#[derive(Debug)]
struct SnapshotData {
    entry_path: String,
    unresolved: Vec<superbean_booking::Unresolved>,
    state: PluginState,
    prices: PriceMap,
    long_string: Option<String>,
    pythonpath: BTreeSet<String>,
    origins: Vec<Option<SourceDirective>>,
}
impl Snapshot {
    /// Original entry path supplied by the host.
    pub fn entry_path(&self) -> &str {
        &self.0.entry_path
    }
    /// The unique parsed source of an entry, when the pipeline can establish it.
    pub fn source_directive(&self, index: usize) -> Option<&SourceDirective> {
        self.0.origins.get(index)?.as_ref()
    }
    pub fn unresolved(&self) -> &[superbean_booking::Unresolved] {
        &self.0.unresolved
    }
    pub fn entries(&self) -> &[Directive] {
        &self.0.state.entries
    }
    pub fn errors(&self) -> &[Diagnostic] {
        &self.0.state.diagnostics
    }
    pub fn options(&self) -> &Options {
        &self.0.state.options
    }
    pub fn prices(&self) -> &PriceMap {
        &self.0.prices
    }
    pub fn long_string_option(&self) -> Option<&str> {
        self.0.long_string.as_deref()
    }
    pub fn pythonpath(&self) -> &BTreeSet<String> {
        &self.0.pythonpath
    }
    pub fn realization(&self) -> Result<RealAccount<'_>, DecimalError> {
        realization::realize(self.entries(), [])
    }
}
#[derive(Clone, Debug)]
pub enum Step {
    NeedFile {
        id: u64,
        path: String,
    },
    NeedDirectory {
        id: u64,
        path: String,
    },
    /// Only asks if the file is there. Documents can be large.
    NeedExists {
        id: u64,
        path: String,
    },
    NeedPlugin {
        message: Message,
    },
    Done(Snapshot),
    Failed(Failure),
}
#[derive(Clone)]
enum Work {
    Read(String),
    Literal(String, String),
    StartGlob(String, String, String),
    Glob(String, String),
    EndGlob(String, usize),
    Book,
    Scan(String, String),
    Document(usize),
    Run(String, Option<String>),
    Finish,
}
pub struct Load {
    unresolved: Vec<superbean_booking::Unresolved>,
    request: Request,
    queue: VecDeque<Work>,
    files: VecDeque<String>,
    parsed: Vec<ParsedDirective>,
    provenance: provenance::Provenance,
    state: PluginState,
    seen: BTreeMap<String, (i128, usize)>,
    pending: Option<Step>,
    worker_io: Option<u64>,
    id: u64,
    long_string: Option<String>,
    accounts: BTreeSet<Account>,
    worker_cwd: Option<String>,
    virtual_files: BTreeSet<String>,
    pythonpath: BTreeSet<String>,
    literal_includes: BTreeMap<String, String>,
    auto_plugins: Vec<(String, Option<String>)>,
}
pub(crate) fn error(code: ErrorCode, source: &Source, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        source: source.clone(),
        code,
        message: message.into(),
        severity: Severity::Error,
        plugin_class: None,
        entry: None,
    }
}
impl Load {
    pub fn new(mut request: Request) -> Self {
        request.roots = request
            .roots
            .iter()
            .filter(|r| r.starts_with('/'))
            .map(|r| join("/", r))
            .collect();
        request.file = join("/", &request.file);
        let files = VecDeque::from([request.file.clone()]);
        Self {
            unresolved: vec![],
            request,
            files,
            queue: VecDeque::new(),
            parsed: vec![],
            provenance: Default::default(),
            state: PluginState {
                entries: vec![],
                diagnostics: vec![],
                options: Options::default(),
            },
            seen: BTreeMap::new(),
            pending: None,
            worker_io: None,
            id: 0,
            long_string: None,
            accounts: BTreeSet::new(),
            worker_cwd: None,
            virtual_files: BTreeSet::from(["/<string>".into()]),
            pythonpath: BTreeSet::new(),
            literal_includes: BTreeMap::new(),
            auto_plugins: Vec::new(),
        }
    }
    /// Drive a worker load from multiple sources, using the caller's virtual cwd for text.
    pub fn for_worker(
        request: Request,
        paths: Vec<String>,
        virtual_files: BTreeSet<String>,
        cwd: String,
        auto_plugins: Vec<(String, Option<String>)>,
    ) -> Self {
        let mut load = Self::new(request);
        load.files = paths.into();
        load.virtual_files = virtual_files;
        load.worker_cwd = Some(cwd);
        load.auto_plugins = auto_plugins;
        load
    }
    pub fn cancel(&self) {
        self.request.cancel.cancel()
    }
    pub fn committed(&self) -> &PluginState {
        match &self.pending {
            Some(Step::Done(s)) => &s.0.state,
            _ => &self.state,
        }
    }
    fn report(&mut self, code: ErrorCode, s: impl Into<String>) {
        self.state
            .diagnostics
            .push(error(code, &Source::plugin("<load>", 0), s))
    }
    fn report_missing_plugin_runner(&mut self, module: &str) {
        if plugins::lookup(module).is_some() {
            self.report(
                ErrorCode::Plugin,
                format!("NeedsPython: {module} configuration requires a Python runner"),
            );
        } else {
            self.report(
                ErrorCode::PluginUnavailable,
                format!("Python plugin unsupported: {module}"),
            );
        }
    }
    pub fn step(&mut self) -> Step {
        if !matches!(self.pending, Some(Step::Done(_) | Step::Failed(_)))
            && self.request.cancel.check().is_err()
        {
            self.pending = Some(Step::Failed(Failure::Cancelled));
        }
        if let Some(s) = &self.pending {
            return s.clone();
        }
        let s = self.advance().unwrap_or_else(Step::Failed);
        self.pending = Some(s.clone());
        s
    }
    fn advance(&mut self) -> Result<Step, Failure> {
        loop {
            self.request.cancel.check()?;
            if self.files.len() > self.request.max_files {
                return Err(Failure::Limit);
            }
            if self.queue.is_empty() {
                if let Some(path) = self.files.pop_front() {
                    if self.seen.contains_key(&path) {
                        self.report(
                            ErrorCode::Include,
                            format!("Duplicate filename parsed: \"{path}\""),
                        );
                        continue;
                    }
                    if self.seen.len() >= self.request.max_files {
                        return Err(Failure::Limit);
                    }
                    self.queue.push_back(Work::Read(path))
                } else {
                    self.queue.push_back(Work::Book)
                }
            }
            self.id += 1;
            let id = self.id;
            let task = self.queue.front().unwrap().clone();
            match &task {
                Work::Read(p) | Work::Glob(p, _) | Work::Scan(p, _) => {
                    if !allowed(&self.request.roots, p) {
                        self.report(ErrorCode::Include, format!("Unauthorized path: {p}"));
                    } else if matches!(task, Work::Read(_)) {
                        return Ok(Step::NeedFile {
                            id,
                            path: p.clone(),
                        });
                    } else {
                        self.request.max_directories = self
                            .request
                            .max_directories
                            .checked_sub(1)
                            .ok_or(Failure::Limit)?;
                        return Ok(Step::NeedDirectory {
                            id,
                            path: p.clone(),
                        });
                    }
                }
                Work::Literal(path, name) => {
                    self.literal_includes
                        .entry(path.clone())
                        .or_insert_with(|| name.clone());
                    self.files.push_back(path.clone());
                }
                Work::StartGlob(root, pattern, name) => {
                    self.queue
                        .insert(1, Work::Glob(root.clone(), pattern.clone()));
                    self.queue
                        .insert(2, Work::EndGlob(name.clone(), self.files.len()));
                }
                Work::EndGlob(pattern, n) => {
                    if self.files.len() == *n {
                        self.report(
                            ErrorCode::Include,
                            format!("File glob \"{pattern}\" does not match any files"),
                        )
                    }
                }
                Work::Book => self.book()?,
                Work::Document(i) => {
                    let d = &self.state.entries[*i];
                    if let Entry::Document { filename, .. } = &d.entry {
                        if allowed(&self.request.roots, filename) {
                            return Ok(Step::NeedExists {
                                id,
                                path: filename.clone(),
                            });
                        }
                        self.state.diagnostics.push(error(
                            ErrorCode::Document,
                            &d.source,
                            "Unauthorized document",
                        ));
                    }
                }
                Work::Run(module, config) => {
                    self.state.entries.sort_by_key(Directive::sort_key);
                    if pipeline_op(module) {
                        if config.is_some() {
                            let count = if module == "beancount.ops.documents" {
                                2
                            } else {
                                1
                            };
                            for _ in 0..count {
                                self.report(
                                    ErrorCode::Plugin,
                                    format!("{module} takes no configuration"),
                                );
                            }
                        } else {
                            match module.as_str() {
                                "beancount.ops.pad" => {
                                    pipeline::pad(&mut self.state, &self.request.cancel)?
                                }
                                "beancount.ops.balance" => pipeline::balance_partial(
                                    &mut self.state,
                                    &self.request.cancel,
                                    &self.unresolved,
                                )?,
                                _ => self.documents(),
                            }
                        }
                    } else if let plugins::Resolution::Native(plugin) =
                        plugins::resolve(module, config.as_deref())
                    {
                        let mut options = self.state.options.clone();
                        match pipeline::apply_plugin_partial(
                            plugin,
                            module,
                            self.state.entries.clone(),
                            &mut options,
                            config.as_deref(),
                            &self.unresolved,
                        ) {
                            Ok((mut entries, errors)) => {
                                entries.sort_by_key(Directive::sort_key);
                                self.state.entries = entries;
                                self.state.options = options;
                                self.state.diagnostics.extend(errors)
                            }
                            Err(e) => self.report(ErrorCode::Plugin, e),
                        }
                    } else if self.request.require_validation {
                        self.report_missing_plugin_runner(module);
                    } else {
                        let req = superbean_plugin::Request {
                            module: module.clone(),
                            config: config.clone(),
                            files: self.request.plugin_files.clone(),
                            state: self.state.clone(),
                        };
                        return Ok(Step::NeedPlugin {
                            message: Message {
                                load: self.request.load_id,
                                call: id,
                                body: Body::Run(Box::new(req)),
                            },
                        });
                    }
                }
                Work::Finish => {
                    let s = &mut self.state;
                    s.entries.sort_by_key(Directive::sort_key);
                    let cancel = &self.request.cancel;
                    pipeline::validate_partial(s, cancel, &self.unresolved)?;
                    cancel.check()?;
                    if self.worker_cwd.is_none() {
                        s.freeze();
                    }
                    let prices = PriceMap::build(&s.entries)?;
                    cancel.check()?;
                    let origins = self.provenance.origins(&s.entries);
                    return Ok(Step::Done(Snapshot(Arc::new(SnapshotData {
                        entry_path: self.request.file.clone(),
                        unresolved: std::mem::take(&mut self.unresolved),
                        state: PluginState {
                            entries: std::mem::take(&mut s.entries),
                            options: std::mem::take(&mut s.options),
                            diagnostics: std::mem::take(&mut s.diagnostics),
                        },
                        prices,
                        long_string: self.long_string.take(),
                        pythonpath: std::mem::take(&mut self.pythonpath),
                        origins,
                    }))));
                }
            }
            self.queue.pop_front();
        }
    }
    fn book(&mut self) -> Result<(), Failure> {
        let s = &mut self.state;
        let o = &mut s.options;
        if self.request.require_validation {
            o.plugin_processing_mode = ProcessingMode::Default;
        }
        let mut currencies = BTreeSet::new();
        o.operating_currency
            .retain(|c| currencies.insert(c.clone()));
        let mut hash = md5::Context::new();
        o.include.clear();
        for (file, (ns, size)) in &self.seen {
            if self.virtual_files.contains(file) {
                continue;
            }
            o.include.push(file.clone());
            hash.consume(file.as_bytes());
            // The baseline serializes stat fields as binary64, never ledger amounts.
            hash.consume(options::stat_bytes(*ns));
            hash.consume(options::stat_bytes(*size as i128));
        }
        o.input_hash = format!("{:x}", hash.finalize());
        self.parsed.sort_by_key(ParsedDirective::sort_key);
        self.request.cancel.check()?;
        let result =
            superbean_booking::book_with_check(&self.parsed, o, || self.request.cancel.check())?;
        self.parsed = vec![];
        self.unresolved = result.unresolved;
        s.entries = result.directives;
        s.diagnostics.extend(result.diagnostics);
        let default = o.plugin_processing_mode == ProcessingMode::Default;
        if default {
            self.queue
                .push_back(Work::Run("beancount.ops.documents".into(), None));
        }
        for (m, c) in &o.plugin {
            self.queue.push_back(Work::Run(m.clone(), c.clone()));
        }
        if default {
            for (module, config) in std::mem::take(&mut self.auto_plugins) {
                self.queue.push_back(Work::Run(module, config));
            }
            self.queue
                .push_back(Work::Run("beancount.ops.pad".into(), None));
            self.queue
                .push_back(Work::Run("beancount.ops.balance".into(), None));
        }
        self.queue.push_back(Work::Finish);
        Ok(())
    }
    fn documents(&mut self) {
        let s = &self.state;
        let mut jobs = VecDeque::new();
        if !s.options.documents.is_empty() {
            self.accounts = s
                .entries
                .iter()
                .flat_map(pipeline::accounts)
                .cloned()
                .collect();
            for dir in &s.options.documents {
                jobs.push_back(Work::Scan(
                    join(self.base_directory(&self.request.file), dir),
                    String::new(),
                ));
            }
        }
        for (i, d) in s.entries.iter().enumerate() {
            if matches!(d.entry, Entry::Document { .. }) {
                jobs.push_back(Work::Document(i));
            }
        }
        for job in jobs.into_iter().rev() {
            self.queue.insert(1, job);
        }
    }
    fn base_directory<'a>(&'a self, path: &'a str) -> &'a str {
        if self.virtual_files.contains(path) {
            self.worker_cwd.as_deref().unwrap_or("/")
        } else {
            parent(path)
        }
    }
    pub fn resume_file(
        &mut self,
        id: u64,
        answer: Result<FileData, String>,
    ) -> Result<(), Failure> {
        if !matches!(self.pending,Some(Step::NeedFile{id:i,..}) if i==id) {
            return Err(Failure::WrongAnswer);
        }
        if let Some(call) = self.worker_io.take() {
            self.worker_reply(
                call,
                answer.map_or_else(Body::FileError, |data| Body::Contents(data.bytes)),
            );
            return Ok(());
        }
        self.pending = None;
        match self.queue.pop_front() {
            Some(Work::Read(path)) => {
                let data = match answer {
                    Ok(data) => data,
                    Err(error) => {
                        let message = if error.starts_with("No such file") {
                            if let Some(name) = self.literal_includes.get(&path) {
                                format!("File glob \"{name}\" does not match any files")
                            } else {
                                format!("File \"{path}\" does not exist")
                            }
                        } else {
                            format!("Cannot read {path}: {error}")
                        };
                        self.report(ErrorCode::Include, message);
                        return Ok(());
                    }
                };
                let Some(left) = self.request.max_bytes.checked_sub(data.bytes.len()) else {
                    self.pending = Some(Step::Failed(Failure::Limit));
                    return Ok(());
                };
                self.request.max_bytes = left;
                let first = self.seen.is_empty();
                self.seen
                    .insert(path.clone(), (data.modified_ns, data.bytes.len()));
                let mut parsed = superbean_syntax::parse(
                    if self.virtual_files.contains(&path) {
                        "<string>"
                    } else {
                        &path
                    },
                    &data.bytes,
                    Default::default(),
                );
                validate_accounts(&mut parsed);
                self.provenance.record(&path, &parsed.directives);
                let base = self.base_directory(&path).to_owned();
                if parsed.options.insert_pythonpath && !self.virtual_files.contains(&path) {
                    self.pythonpath.insert(base.clone());
                }
                for d in &mut parsed.directives {
                    self.request.cancel.check()?;
                    if let Entry::Document { filename, .. } = &mut d.entry {
                        *filename = join(&base, filename)
                    }
                }
                self.parsed.extend(std::mem::take(&mut parsed.directives));
                self.state.diagnostics.append(&mut parsed.diagnostics);
                if parsed.options.include.len() > self.request.max_files {
                    self.pending = Some(Step::Failed(Failure::Limit));
                    return Ok(());
                }
                for name in std::mem::take(&mut parsed.options.include) {
                    let pattern = join(&base, &name);
                    if let Some(pos) = pattern.find(['*', '?', '[']) {
                        let split = pattern[..pos].rfind('/').unwrap_or(0);
                        let root = if split == 0 { "/" } else { &pattern[..split] };
                        self.queue.push_back(Work::StartGlob(
                            root.to_string(),
                            pattern[split + 1..].to_string(),
                            name,
                        ));
                    } else {
                        self.queue.push_back(Work::Literal(pattern, name))
                    }
                }
                if first {
                    self.long_string = long_string_option(&parsed);
                    self.state.options = parsed.options
                } else {
                    options::merge(&mut self.state.options, parsed.options)
                }
            }
            _ => return Err(Failure::WrongAnswer),
        }
        Ok(())
    }
    pub fn resume_exists(&mut self, id: u64, answer: Result<bool, String>) -> Result<(), Failure> {
        if !matches!(self.pending,Some(Step::NeedExists{id:i,..}) if i==id) {
            return Err(Failure::WrongAnswer);
        }
        let Some(Work::Document(i)) = self.queue.pop_front() else {
            return Err(Failure::WrongAnswer);
        };
        self.pending = None;
        let directive = &self.state.entries[i];
        let problem = match answer {
            Ok(true) => return Ok(()),
            Ok(false) => {
                let Entry::Document { filename, .. } = &directive.entry else {
                    return Err(Failure::WrongAnswer);
                };
                format!("File does not exist: \"{filename}\"")
            }
            Err(e) => e,
        };
        let mut diagnostic = error(ErrorCode::Document, &directive.source, problem);
        diagnostic.entry = Some(RelatedEntry::Booked(Box::new(directive.clone())));
        self.state.diagnostics.push(diagnostic);
        Ok(())
    }
    pub fn resume_directory(
        &mut self,
        id: u64,
        answer: Result<Vec<Child>, String>,
    ) -> Result<(), Failure> {
        self.resume_listing(
            id,
            answer.map(|children| Listing {
                children,
                ..Listing::default()
            }),
        )
    }
    fn resume_listing(&mut self, id: u64, answer: Result<Listing, String>) -> Result<(), Failure> {
        if !matches!(self.pending,Some(Step::NeedDirectory{id:i,..}) if i==id) {
            return Err(Failure::WrongAnswer);
        }
        if answer
            .as_ref()
            .is_ok_and(|v| v.children.iter().any(|c| !valid(&c.name)))
        {
            return Err(Failure::WrongAnswer);
        }
        let mut dangling = BTreeSet::new();
        let answer = answer.map(|listing| {
            dangling = listing.dangling;
            for message in listing.errors {
                let code = if matches!(self.queue.front(), Some(Work::Scan(..))) {
                    ErrorCode::Document
                } else {
                    ErrorCode::Include
                };
                self.report(code, message);
            }
            listing.children
        });
        if let Some(call) = self.worker_io.take() {
            self.worker_reply(
                call,
                answer.map_or_else(Body::FileError, |v| {
                    Body::Directory(
                        v.into_iter()
                            .map(|mut child| {
                                if child.directory {
                                    child.name.push('/');
                                }
                                child.name
                            })
                            .collect(),
                    )
                }),
            );
            return Ok(());
        }
        self.pending = None;
        match self.queue.pop_front() {
            Some(Work::Glob(base, pattern)) => {
                let (part, rest) = pattern.split_once('/').unwrap_or((&pattern, ""));
                let mut work = vec![];
                if part == "**" && !rest.is_empty() {
                    work.push(Work::Glob(base.clone(), rest.into()))
                }
                let children = match answer {
                    Ok(children) => children,
                    Err(e) => {
                        self.report(ErrorCode::Include, format!("Cannot list {base}: {e}"));
                        return Ok(());
                    }
                };
                for c in children {
                    self.request.cancel.check()?;
                    if !files::matches(part, &c.name) {
                        continue;
                    }
                    let path = join(&base, &c.name);
                    if c.directory {
                        if part == "**" {
                            work.push(Work::Glob(path, pattern.clone()))
                        } else if !rest.is_empty() {
                            work.push(Work::Glob(path, rest.into()))
                        }
                    } else if rest.is_empty() {
                        self.files.push_back(path)
                    }
                }
                for job in work.into_iter().rev() {
                    self.queue.push_front(job)
                }
            }
            Some(Work::Scan(path, prefix)) => {
                let source = Source::file(
                    self.state.options.filename.as_deref().unwrap_or("<string>"),
                    0,
                );
                let children = match answer {
                    Ok(v) => v,
                    Err(e) => {
                        self.state
                            .diagnostics
                            .push(error(ErrorCode::Document, &source, e));
                        return Ok(());
                    }
                };
                let mut dirs = vec![];
                for child in children {
                    self.request.cancel.check()?;
                    let filename = join(&path, &child.name);
                    if child.directory {
                        let account = if prefix.is_empty() {
                            child.name
                        } else {
                            format!("{prefix}:{}", child.name)
                        };
                        if pipeline::document_directory(&self.accounts, &account) {
                            dirs.push(Work::Scan(filename, account))
                        }
                    } else if self.accounts.contains(&Account::from(prefix.as_str())) {
                        let index = self.state.entries.len();
                        pipeline::document(
                            &mut self.state,
                            &source,
                            &prefix,
                            filename,
                            &child.name,
                        );
                        if dangling.contains(&child.name) && self.state.entries.len() > index {
                            self.queue.push_front(Work::Document(index));
                        }
                    }
                }
                for dir in dirs.into_iter().rev() {
                    self.queue.push_front(dir)
                }
            }
            _ => return Err(Failure::WrongAnswer),
        }
        Ok(())
    }
    fn worker_reply(&mut self, call: u64, body: Body) {
        self.pending = Some(Step::NeedPlugin {
            message: Message {
                load: self.request.load_id,
                call,
                body,
            },
        });
    }
    /// Read/List suspend the same invocation. The next NeedPlugin carries
    /// the file reply and retains the original worker call id.
    pub fn resume_plugin(&mut self, mut msg: Message) -> Result<(), Failure> {
        if !matches!(&self.pending,Some(Step::NeedPlugin{message}) if message.load==msg.load&&message.call==msg.call)
        {
            discard_message_metadata(&mut msg.body);
            return Err(Failure::WrongAnswer);
        }
        match msg.body {
            Body::Read(ref name) | Body::List(ref name) => {
                let path = join(parent(&self.request.file), name);
                if !allowed(&self.request.roots, &path) {
                    self.worker_reply(msg.call, Body::FileError("Unauthorized path".into()));
                } else {
                    self.worker_io = Some(msg.call);
                    self.id += 1;
                    let id = self.id;
                    self.pending = Some(if matches!(msg.body, Body::Read(_)) {
                        Step::NeedFile { id, path }
                    } else {
                        Step::NeedDirectory { id, path }
                    });
                }
                return Ok(());
            }
            Body::Success(mut s) => {
                if let Err((source, reason)) =
                    superbean_plugin::check_plugin_output(&s.entries, &s.diagnostics, &s.options)
                {
                    pipeline::discard_plugin_metadata(&mut s.entries, &mut s.diagnostics);
                    let source = source.unwrap_or_else(|| Source::plugin("<load>", 0));
                    self.state
                        .diagnostics
                        .push(error(ErrorCode::Plugin, &source, reason));
                } else {
                    self.provenance
                        .accept_worker(&self.state.entries, &mut s.entries);
                    s.entries.sort_by_key(Directive::sort_key);
                    self.state = *s
                }
            }
            Body::Failure { message, traceback } => {
                self.report(ErrorCode::Plugin, format!("{message}\n{traceback}"))
            }
            _ => {
                discard_message_metadata(&mut msg.body);
                return Err(Failure::WrongAnswer);
            }
        }
        self.queue.pop_front();
        self.pending = None;
        Ok(())
    }
}

fn discard_message_metadata(body: &mut Body) {
    let state = match body {
        Body::Success(state) => state.as_mut(),
        Body::Run(request) => &mut request.state,
        _ => return,
    };
    pipeline::discard_plugin_metadata(&mut state.entries, &mut state.diagnostics);
}

pub fn load_string(text: &str) -> Result<Snapshot, Failure> {
    load(
        Request::new("/<string>", ["/"]),
        &Memory(BTreeMap::from([(
            "/<string>".into(),
            text.as_bytes().to_vec(),
        )])),
        None,
    )
}
/// Longest delay before a waiting load sees a cancel.
const CANCEL_CHECK: std::time::Duration = std::time::Duration::from_millis(20);
pub fn load(
    request: Request,
    source: &dyn FileSource,
    runner: Option<&dyn PluginRunner>,
) -> Result<Snapshot, Failure> {
    let runner = runner.filter(|_| !request.require_validation);
    let session = runner.and_then(PluginRunner::for_load);
    let runner = session.as_deref().or(runner);
    let mut l = Load::new(request);
    let mut started = false;
    let result = drive(&mut l, source, runner, &mut started);
    if let Some(runner) = runner
        && started
    {
        runner.end_load();
    }
    result
}

fn pipeline_op(module: &str) -> bool {
    matches!(
        module,
        "beancount.ops.pad" | "beancount.ops.balance" | "beancount.ops.documents"
    )
}

fn drive(
    l: &mut Load,
    source: &dyn FileSource,
    runner: Option<&dyn PluginRunner>,
    started: &mut bool,
) -> Result<Snapshot, Failure> {
    let mut configured = false;
    if l.request.prestart_python
        && let Some(r) = runner
    {
        l.request.cancel.check()?;
        *started = r.prestart(l.request.load_id);
    }
    loop {
        match l.step() {
            Step::Done(s) => return Ok(s),
            Step::Failed(e) => return Err(e),
            Step::NeedFile { id, path } => {
                let entry = l.seen.is_empty();
                l.resume_file(id, source.read(&path))?;
                if entry
                    && !l.request.prestart_python
                    && let Some(r) = runner
                    && l.state.options.plugin.iter().any(|(module, config)| {
                        !pipeline_op(module)
                            && !matches!(
                                plugins::resolve(module, config.as_deref()),
                                plugins::Resolution::Native(_)
                            )
                    })
                {
                    *started = r.prestart(l.request.load_id);
                }
            }
            Step::NeedDirectory { id, path } => {
                let mut listing = source.listing(&path);
                // EndGlob reports a missing directory as an unmatched pattern.
                // Keep listing errors for inaccessible or unreadable directories.
                if listing.is_err()
                    && matches!(l.queue.front(), Some(Work::Glob(..)))
                    && l.worker_io.is_none()
                    && matches!(source.exists(&path), Ok(false))
                {
                    listing = Ok(Listing::default());
                }
                l.resume_listing(id, listing)?;
            }
            Step::NeedExists { id, path } => l.resume_exists(id, source.exists(&path))?,
            Step::NeedPlugin { message } => {
                let Some(r) = runner else {
                    let Body::Run(req) = message.body else {
                        return Err(Failure::WrongAnswer);
                    };
                    l.report_missing_plugin_runner(&req.module);
                    l.pending = None;
                    l.queue.pop_front();
                    continue;
                };
                if !configured {
                    r.begin_load(&l.pythonpath);
                    configured = true;
                    *started = true;
                }
                let (load, call) = (message.load, message.call);
                let reply = |body| Message { load, call, body };
                let result = (|| -> Result<Message, String> {
                    r.send(message)?;
                    loop {
                        if l.request.cancel.check().is_err() {
                            r.send(reply(Body::Cancel))?;
                            return Err("Cancelled".into());
                        }
                        let Some(mut msg) = r.poll(CANCEL_CHECK)? else {
                            continue;
                        };
                        if msg.load != load || msg.call != call {
                            discard_message_metadata(&mut msg.body);
                            return Err("Wrong plugin response id".into());
                        }
                        return Ok(msg);
                    }
                })();
                l.resume_plugin(result.unwrap_or_else(|message| {
                    reply(Body::Failure {
                        message,
                        traceback: String::new(),
                    })
                }))?;
            }
        }
    }
}
