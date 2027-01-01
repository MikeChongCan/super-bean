//! Native bindings. Loading blocks the caller. Use a background thread and
//! cancel from another thread. A cancelled loader stays cancelled.
//! Ledgers are immutable and may be shared across threads.
use api::{
    Amount, Argument, BalanceRow, Booking, ByteRange, Cell, Column, Cost, Diagnostic, Directive,
    DisplayContext, Draft, Edit, Kind, Lot, MetaValue, MetadataItem, Operation, Options, Pair,
    ParsedCost, ParsedPosting, ParsedPrice, ParsedTransaction, PartialAmount, Plugin, Posting,
    Precision, Price, ProcessingMode, Severity, Table, TotalCost, Transaction, UnresolvedPosting,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, OnceLock},
};
use superbean_api as api;
uniffi::setup_scaffolding!();

macro_rules! records { ($($item:item)*) => {$(#[uniffi::remote(Record)] $item)*}; }
macro_rules! enums { ($($item:item)*) => {$(#[uniffi::remote(Enum)] $item)*}; }
include!("../../api/src/schema.rs");

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LedgerError {
    #[error("Load cancelled")]
    Cancelled,
    #[error("Load limit exceeded")]
    Limit,
    #[error("Unexpected worker reply")]
    WorkerProtocol,
    #[error("Decimal error: {detail}")]
    Decimal { detail: String },
    #[error("Expected YYYY-MM-DD")]
    InvalidDate,
    #[error("Invalid directive index or byte range")]
    InvalidIndex,
    #[error("Source SHA-256 changed")]
    Changed,
    #[error("Generated directives have no editable source")]
    Generated,
    #[error("Cannot print this directive")]
    InvalidDraft,
    #[error("Query failed: {detail}")]
    Query { detail: String },
    #[error("Invalid data: {detail}")]
    Data { detail: String },
    #[error("I/O error: {detail}")]
    Io { detail: String },
    #[error("Callback failed: {detail}")]
    Callback { detail: String },
    #[error("Rust panic: {detail}")]
    Panic { detail: String },
}
impl From<uniffi::UnexpectedUniFFICallbackError> for LedgerError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Callback {
            detail: e.to_string(),
        }
    }
}
impl From<api::Error> for LedgerError {
    fn from(e: api::Error) -> Self {
        use api::{Error as E, Failure as F};
        match e {
            E::Load(F::Cancelled) => Self::Cancelled,
            E::Load(F::Limit) => Self::Limit,
            E::Load(F::WrongAnswer) => Self::WorkerProtocol,
            E::Load(F::Decimal(d)) => Self::Decimal {
                detail: format!("{d:?}"),
            },
            E::Date => Self::InvalidDate,
            E::Index => Self::InvalidIndex,
            E::Changed => Self::Changed,
            E::Generated => Self::Generated,
            E::Print => Self::InvalidDraft,
            E::Query(detail) => Self::Query { detail },
            E::Data(detail) => Self::Data { detail },
            E::Io(detail) => Self::Io { detail },
        }
    }
}
pub(crate) fn guard<T>(f: impl FnOnce() -> Result<T, LedgerError>) -> Result<T, LedgerError> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|e| {
        Err(LedgerError::Panic {
            detail: e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown panic".into()),
        })
    })
}
#[derive(uniffi::Record)]
pub struct Child {
    pub name: String,
    pub directory: bool,
}
#[derive(uniffi::Record)]
pub struct FileData {
    pub bytes: Vec<u8>,
    pub modified_ns: i64,
}
/// Enforce authorized roots after symlink resolution. List immediate children only.
#[uniffi::export(foreign)]
pub trait FileSource: Send + Sync {
    fn read(&self, path: String) -> Result<FileData, LedgerError>;
    fn list(&self, path: String) -> Result<Vec<Child>, LedgerError>;
    fn exists(&self, path: String) -> Result<bool, LedgerError>;
}
struct Files(Arc<dyn FileSource>);
impl api::FileSource for Files {
    fn read(&self, path: &str) -> Result<api::FileData, String> {
        self.0
            .read(path.into())
            .map(|f| api::FileData {
                bytes: f.bytes,
                modified_ns: f.modified_ns.into(),
            })
            .map_err(|e| e.to_string())
    }
    fn list(&self, path: &str) -> Result<Vec<api::Child>, String> {
        self.0
            .list(path.into())
            .map(|v| {
                v.into_iter()
                    .map(|c| api::Child {
                        name: c.name,
                        directory: c.directory,
                    })
                    .collect()
            })
            .map_err(|e| e.to_string())
    }
    fn exists(&self, path: &str) -> Result<bool, String> {
        self.0.exists(path.into()).map_err(|e| e.to_string())
    }
}
/// Transport for worker frames. Poll returns null when the timeout expires.
#[uniffi::export(foreign)]
pub trait PluginRunner: Send + Sync {
    fn prestart(&self) -> Result<(), LedgerError>;
    fn begin_load(&self, paths: Vec<String>) -> Result<(), LedgerError>;
    fn send(&self, frame: Vec<u8>) -> Result<(), LedgerError>;
    fn poll(&self, timeout_ms: u64) -> Result<Option<Vec<u8>>, LedgerError>;
    fn end_load(&self) -> Result<(), LedgerError>;
}
pub(crate) struct Runner(Arc<dyn PluginRunner>, OnceLock<LedgerError>);
impl Runner {
    pub(crate) fn new(runner: Arc<dyn PluginRunner>) -> Self {
        Self(runner, OnceLock::new())
    }
}
impl api::PluginRunner for Runner {
    fn prestart(&self, _: u64) -> bool {
        if self.1.get().is_some() {
            return false;
        }
        if let Err(e) = self.0.prestart() {
            let _ = self.1.set(e);
            return false;
        }
        true
    }
    fn begin_load(&self, paths: &std::collections::BTreeSet<String>) {
        if self.1.get().is_some() {
            return;
        }
        if let Err(e) = self.0.begin_load(paths.iter().cloned().collect()) {
            self.end_load();
            let _ = self.1.set(e);
        }
    }
    fn end_load(&self) {
        if self.1.get().is_some() {
            return;
        }
        if let Err(e) = self.0.end_load() {
            let _ = self.1.set(e);
        }
    }
    fn send(&self, message: api::Message) -> Result<(), String> {
        if let Some(e) = self.1.get() {
            return Err(e.to_string());
        }
        self.0
            .send(api::encode(&message).map_err(|e| format!("{e:?}"))?)
            .map_err(|e| e.to_string())
    }
    fn poll(&self, timeout: std::time::Duration) -> Result<Option<api::Message>, String> {
        self.0
            .poll(timeout.as_millis() as u64)
            .map_err(|e| e.to_string())?
            .map(|b| api::decode(&b).map_err(|e| format!("{e:?}")))
            .transpose()
    }
}
#[derive(uniffi::Object, Default)]
pub struct Loader(api::Cancel, std::sync::atomic::AtomicBool);
#[uniffi::export]
impl Loader {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn cancel(&self) {
        self.0.cancel()
    }
    /// Request worker startup before reading the entry file.
    pub fn prestart_python(&self) {
        self.1.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    /// Blocking. Cancellation takes effect after a pending callback returns.
    pub fn load(
        &self,
        file: String,
        roots: Vec<String>,
        files: Arc<dyn FileSource>,
        runner: Option<Arc<dyn PluginRunner>>,
    ) -> Result<Arc<Ledger>, LedgerError> {
        guard(|| {
            let mut r = api::Request::new(file, roots);
            r.cancel = self.0.clone();
            r.prestart_python = self.1.load(std::sync::atomic::Ordering::Relaxed);
            let runner = runner.map(Runner::new);
            let snapshot = api::load_ledger(
                r,
                &Files(files),
                runner.as_ref().map(|r| r as &dyn api::PluginRunner),
            )?;
            if let Some(e) = runner.and_then(|r| r.1.into_inner()) {
                return Err(e);
            }
            Ok(Arc::new(Ledger(snapshot)))
        })
    }
}
#[derive(uniffi::Object)]
pub struct Ledger(api::Snapshot);
#[uniffi::export]
impl Ledger {
    pub fn count(&self) -> Result<u64, LedgerError> {
        guard(|| Ok(self.0.count()))
    }
    pub fn unresolved(
        &self,
        start: u32,
        count: u32,
    ) -> Result<Vec<UnresolvedPosting>, LedgerError> {
        guard(|| Ok(self.0.unresolved(start as usize, count as usize)))
    }
    pub fn directives(&self, start: u32, count: u32) -> Result<Vec<Directive>, LedgerError> {
        guard(|| Ok(self.0.directives(start as usize, count as usize)?))
    }
    pub fn errors(&self, start: u32, count: u32) -> Result<Vec<Diagnostic>, LedgerError> {
        guard(|| Ok(self.0.errors(start as usize, count as usize)))
    }
    pub fn prices(&self, start: u32, count: u32) -> Result<Vec<Price>, LedgerError> {
        guard(|| Ok(self.0.prices(start as usize, count as usize)))
    }
    pub fn accounts(
        &self,
        at: Option<String>,
        children: bool,
        start: u32,
        count: u32,
    ) -> Result<Vec<BalanceRow>, LedgerError> {
        guard(|| {
            Ok(self
                .0
                .accounts(at.as_deref(), children, start as usize, count as usize)?)
        })
    }
    pub fn options(&self) -> Result<Options, LedgerError> {
        guard(|| Ok(self.0.options()))
    }
    pub fn query(&self, sql: String, today: String, numberify: bool) -> Result<Table, LedgerError> {
        guard(|| Ok(self.0.query(&sql, &today, numberify)?))
    }
    pub fn edit(&self, index: u64, operation: Operation) -> Result<Edit, LedgerError> {
        guard(|| Ok(self.0.edit(index, operation)?))
    }
}
#[uniffi::export]
pub fn build_directive(draft: Draft) -> Result<String, LedgerError> {
    guard(|| Ok(api::build(draft)?))
}
#[uniffi::export]
pub fn apply_edit(edit: Edit, current: String) -> Result<String, LedgerError> {
    guard(|| Ok(edit.apply(&current)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Panics;
    impl FileSource for Panics {
        fn read(&self, _: String) -> Result<FileData, LedgerError> {
            panic!("reader failed")
        }
        fn list(&self, _: String) -> Result<Vec<Child>, LedgerError> {
            panic!("unexpected list")
        }
        fn exists(&self, _: String) -> Result<bool, LedgerError> {
            panic!("unexpected exists")
        }
    }

    #[test]
    fn k2_load_contains_unwind_and_ledger_is_shareable() {
        fn shareable<T: Send + Sync>() {}
        shareable::<Ledger>();
        let result = Loader::new().load("/root".into(), vec!["/".into()], Arc::new(Panics), None);
        assert!(matches!(result, Err(LedgerError::Panic { detail }) if detail=="reader failed"));
    }
}
