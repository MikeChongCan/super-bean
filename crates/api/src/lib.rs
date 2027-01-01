//! Load and inspect a ledger.
//! ```
//! let ledger = superbean_api::load_text("2025-01-01 open Assets:Bank\n").unwrap();
//! assert!(ledger.errors(0, 10).is_empty());
//! assert_eq!(ledger.directives(0, 1).unwrap()[0].date, "2025-01-01");
//! ```
#![deny(missing_docs)]
pub use engine::{
    Cancel, Child, Failure, FileData, FileSource, Listing, Memory, PluginRunner, Request,
};
use sha2::{Digest, Sha256};
use superbean_engine as engine;
use superbean_query::{self as query, QueryValue as V};
use superbean_syntax as syntax;
use superbean_types::{Date, Entry};
pub use syntax::FormatOptions;
mod convert;
mod disk;
mod draft;
mod query_limit;
pub use draft::build;
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};
macro_rules! records { ($($item:item)*) => {$(#[derive(Debug,Clone,PartialEq,Eq)] $item)*}; }
macro_rules! enums { ($($item:item)*) => {records!{$($item)*}}; }
#[allow(missing_docs)]
mod schema;
pub use disk::Disk;
pub use schema::*;
/// Worker message codec for native transports.
pub use superbean_plugin::{Message, decode, encode};
/// API package version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Fatal operation errors. Invalid ledger content is returned in the snapshot.
#[derive(Debug)]
pub enum Error {
    /// Engine failure.
    Load(Failure),
    /// Expected YYYY-MM-DD.
    Date,
    /// Unknown directive index or invalid byte range.
    Index,
    /// Input hash changed.
    Changed,
    /// A generated entry has no editable source.
    Generated,
    /// Cannot print the parsed directive.
    Print,
    /// Invalid BQL or evaluation error.
    Query(String),
    /// Cannot serialize result.
    Data(String),
    /// Filesystem error.
    Io(String),
}
impl From<Failure> for Error {
    fn from(e: Failure) -> Self {
        Self::Load(e)
    }
}
fn date(s: &str) -> Result<Date, Error> {
    let mut parts = s.split('-');
    let mut next = || parts.next().ok_or(Error::Date);
    let d = Date::new(
        next()?.parse().map_err(|_| Error::Date)?,
        next()?.parse().map_err(|_| Error::Date)?,
        next()?.parse().map_err(|_| Error::Date)?,
    )
    .map_err(|_| Error::Date)?;
    if d.to_string() != s {
        return Err(Error::Date);
    }
    Ok(d)
}
/// Immutable booked ledger. Pages use zero-based offset and maximum count.
#[derive(Debug, Clone)]
pub struct Snapshot(engine::Snapshot, Arc<Sources>, Arc<Pages>);

#[derive(Default, Debug)]
struct Pages {
    errors: std::sync::OnceLock<Vec<Option<u64>>>,
    prices: std::sync::OnceLock<Vec<Price>>,
    accounts: std::sync::Mutex<Option<AccountPage>>,
}

#[derive(Debug)]
struct AccountPage {
    end: usize,
    children: bool,
    rows: Vec<Result<BalanceRow, superbean_types::DecimalError>>,
}

fn diagnostic_indices(snapshot: &engine::Snapshot) -> Vec<Option<u64>> {
    use std::{collections::HashMap, mem::discriminant};
    use superbean_types::RelatedEntry;
    let mut parsed = HashMap::new();
    let mut booked = HashMap::new();
    let mut generated = HashMap::new();
    for (index, d) in snapshot.entries().iter().enumerate() {
        #[cfg(test)]
        VISITS.set(VISITS.get() + 1);
        let i = index as u64;
        if let Some(span) = d.span {
            parsed.entry((&d.source, span)).or_insert(i);
            // Balance diagnostics precede the diff_amount update.
            booked
                .entry((&d.source, span, discriminant(&d.entry)))
                .or_insert(i);
        } else {
            generated.entry(d).or_insert(i);
        }
    }
    snapshot
        .errors()
        .iter()
        .map(|e| match e.entry.as_ref()? {
            RelatedEntry::Parsed(p) => parsed.get(&(&p.source, p.span)).copied(),
            RelatedEntry::Booked(b) => match b.span {
                Some(span) => booked
                    .get(&(&b.source, span, discriminant(&b.entry)))
                    .copied(),
                None => generated.get(b.as_ref()).copied(),
            },
        })
        .collect()
}
type Sources = BTreeMap<String, Vec<u8>>;
struct Capture<'a>(&'a dyn FileSource, RefCell<Sources>);
impl FileSource for Capture<'_> {
    fn read(&self, path: &str) -> Result<FileData, String> {
        let data = self.0.read(path)?;
        self.1
            .borrow_mut()
            .entry(path.into())
            .or_insert_with(|| data.bytes.clone());
        Ok(data)
    }
    fn list(&self, path: &str) -> Result<Vec<Child>, String> {
        self.0.list(path)
    }
    fn listing(&self, path: &str) -> std::result::Result<Listing, String> {
        self.0.listing(path)
    }
    fn exists(&self, path: &str) -> Result<bool, String> {
        self.0.exists(path)
    }
}
/// Return a validation cache key only for standalone inputs without external dependencies.
pub fn validation_key(bytes: &[u8]) -> Option<String> {
    let p = syntax::parse("", bytes, Default::default());
    if !p.diagnostics.is_empty()
        || !p.options.documents.is_empty()
        || p.declarations.iter().any(|s| {
            matches!(
                s.declaration,
                syntax::Declaration::Include(_) | syntax::Declaration::Plugin(..)
            )
        })
        || p.directives
            .iter()
            .any(|d| matches!(d.entry, Entry::Document { .. }))
    {
        return None;
    }
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Some(format!("superbean-check {VERSION} {hex}"))
}
/// Load one virtual file.
pub fn load_text(text: &str) -> Result<Snapshot, Error> {
    load_ledger(
        Request::new("/<string>", ["/"]),
        &Memory([("/<string>".into(), text.as_bytes().to_vec())].into()),
        None,
    )
}
/// Run to completion. Clone request.cancel before calling to cancel from another thread.
pub fn load_ledger(
    request: Request,
    files: &dyn FileSource,
    runner: Option<&dyn PluginRunner>,
) -> Result<Snapshot, Error> {
    let source = Capture(files, RefCell::default());
    let snapshot = engine::load(request, &source, runner)?;
    Ok(Snapshot(
        snapshot,
        Arc::new(source.1.into_inner()),
        Arc::default(),
    ))
}
/// Nonblocking load for workers.
pub struct Load(engine::Load, Arc<Sources>, Option<(u64, String)>);
/// Next host action. Respond with the same request ID.
pub enum Step {
    /// Read file bytes.
    File(u64, String),
    /// List immediate children.
    Directory(u64, String),
    /// Check existence without reading.
    Exists(u64, String),
    /// Send an encoded worker frame.
    Plugin(Vec<u8>),
    /// Completed snapshot.
    Done(Snapshot),
}
impl Load {
    /// Start with virtual slash paths.
    pub fn new(r: Request) -> Self {
        Self(engine::Load::new(r), Arc::default(), None)
    }
    /// Request cancellation.
    pub fn cancel(&self) {
        self.0.cancel()
    }
    /// Advance until host work is needed.
    pub fn step(&mut self) -> Result<Step, Error> {
        use engine::Step::*;
        Ok(match self.0.step() {
            NeedFile { id, path } => {
                self.2 = Some((id, path.clone()));
                Step::File(id, path)
            }
            NeedDirectory { id, path } => Step::Directory(id, path),
            NeedExists { id, path } => Step::Exists(id, path),
            NeedPlugin { message } => Step::Plugin(
                superbean_plugin::encode(&message).map_err(|e| Error::Data(format!("{e:?}")))?,
            ),
            Done(s) => Step::Done(Snapshot(s, self.1.clone(), Arc::default())),
            Failed(e) => return Err(e.into()),
        })
    }
    /// Supply a file or read error.
    pub fn file(&mut self, id: u64, data: Result<FileData, String>) -> Result<(), Error> {
        if let Some((pending, path)) = &self.2
            && *pending == id
            && let Ok(d) = &data
        {
            Arc::make_mut(&mut self.1)
                .entry(path.clone())
                .or_insert_with(|| d.bytes.clone());
            self.2 = None;
        }
        Ok(self.0.resume_file(id, data)?)
    }
    /// Supply a listing or directory error.
    pub fn directory(&mut self, id: u64, data: Result<Vec<Child>, String>) -> Result<(), Error> {
        Ok(self.0.resume_directory(id, data)?)
    }
    /// Supply an existence result.
    pub fn exists(&mut self, id: u64, data: Result<bool, String>) -> Result<(), Error> {
        Ok(self.0.resume_exists(id, data)?)
    }
    /// Supply a worker reply.
    pub fn plugin(&mut self, data: &[u8]) -> Result<(), Error> {
        Ok(self.0.resume_plugin(
            superbean_plugin::decode(data).map_err(|e| Error::Data(format!("{e:?}")))?,
        )?)
    }
}
impl Snapshot {
    /// Native names of files read during the load, before any plugin changed options.
    pub fn input_files(&self) -> impl Iterator<Item = std::path::PathBuf> + '_ {
        self.1.keys().map(|p| disk::native(p).into())
    }
    /// Number of booked directives.
    pub fn count(&self) -> u64 {
        self.0.entries().len() as u64
    }
    /// Return booked directives in pipeline order.
    pub fn directives(&self, start: usize, count: usize) -> Result<Vec<Directive>, Error> {
        Ok(self
            .0
            .entries()
            .iter()
            .enumerate()
            .skip(start)
            .take(count)
            .map(|(i, d)| Directive {
                index: i as u64,
                filename: disk::native(&d.source.filename),
                line: d.source.line,
                range: self.0.source_directive(i).map(|s| ByteRange {
                    start: s.span.start,
                    end: s.span.end,
                }),
                generated: self.0.source_directive(i).is_none(),
                date: d.date.to_string(),
                metadata: convert::metadata(&d.meta),
                kind: (&d.entry).into(),
            })
            .collect())
    }
    /// Return postings with missing fields in booking order.
    pub fn unresolved(&self, start: usize, count: usize) -> Vec<UnresolvedPosting> {
        self.0
            .unresolved()
            .iter()
            .skip(start)
            .take(count)
            .map(|row| UnresolvedPosting {
                transaction_filename: disk::native(&row.transaction.filename),
                transaction_line: row.transaction.line,
                index: row.index as u64,
                booked: row.booked,
                posting: draft::from_posting(&row.posting),
            })
            .collect()
    }
    /// Return diagnostics in report order.
    pub fn errors(&self, start: usize, count: usize) -> Vec<Diagnostic> {
        if count == 0 || start >= self.0.errors().len() {
            return vec![];
        }
        let indices = self.2.errors.get_or_init(|| diagnostic_indices(&self.0));
        self.0
            .errors()
            .iter()
            .zip(indices)
            .skip(start)
            .take(count)
            .map(|(e, &directive_index)| Diagnostic {
                filename: disk::native(&e.source.filename),
                line: e.source.line,
                severity: match e.severity {
                    superbean_types::Severity::Warning => Severity::Warning,
                    superbean_types::Severity::Error => Severity::Error,
                },
                error_class: e.class().into(),
                directive_index,
                code: e.code.id().into(),
                message: disk::message(&e.message),
            })
            .collect()
    }
    /// Effective ledger settings.
    pub fn options(&self) -> Options {
        self.0.options().into()
    }
    /// Account balances through the given day, inclusive.
    /// Set children to include descendant balances in each parent.
    pub fn accounts(
        &self,
        at: Option<&str>,
        children: bool,
        start: usize,
        count: usize,
    ) -> Result<Vec<BalanceRow>, Error> {
        let end = at
            .map(date)
            .transpose()?
            .map_or(self.0.entries().len(), |d| {
                self.0.entries().partition_point(|e| e.date <= d)
            });
        if count == 0 {
            return Ok(vec![]);
        }
        // Retain only the most recent cutoff so arbitrary dates cannot grow the cache.
        let mut cache = self.2.accounts.lock().unwrap_or_else(|e| e.into_inner());
        if cache
            .as_ref()
            .is_none_or(|p| (p.end, p.children) != (end, children))
        {
            #[cfg(test)]
            PAGE_VISITS.set(PAGE_VISITS.get() + 1);
            let tree = superbean_booking::realization::realize(&self.0.entries()[..end], [])
                .map_err(Failure::Decimal)?;
            let rows = tree
                .accounts(false)
                .into_iter()
                .skip(1)
                .map(|a| {
                    let total;
                    let balance = if children {
                        total = a.total_balance(false)?;
                        &total
                    } else {
                        &a.balance
                    };
                    Ok(BalanceRow {
                        account: a.account.to_string(),
                        lots: balance.iter().map(Into::into).collect(),
                    })
                })
                .collect();
            *cache = Some(AccountPage {
                end,
                children,
                rows,
            });
        }
        cache
            .as_ref()
            .expect("account page")
            .rows
            .iter()
            .skip(start)
            .take(count)
            .cloned()
            .collect::<Result<_, _>>()
            .map_err(|e| Failure::Decimal(e).into())
    }
    /// Return forward prices by pair and date.
    pub fn prices(&self, start: usize, count: usize) -> Vec<Price> {
        self.2
            .prices
            .get_or_init(|| {
                let p = self.0.prices();
                p.forward_pairs()
                    .iter()
                    .inspect(|_| {
                        #[cfg(test)]
                        PAGE_VISITS.set(PAGE_VISITS.get() + 1);
                    })
                    .flat_map(|(b, q)| p.all(b, q).iter().map(move |(d, n)| (b, q, d, n)))
                    .map(|(b, q, d, n)| Price {
                        base: b.to_string(),
                        quote: q.to_string(),
                        date: d.to_string(),
                        rate: n.to_string(),
                    })
                    .collect()
            })
            .iter()
            .skip(start)
            .take(count)
            .cloned()
            .collect()
    }
    /// Print all booked directives.
    pub fn print(&self) -> Result<String, Error> {
        Ok(self.query("PRINT", "2000-01-01", false)?.text)
    }
    /// Execute BQL with the caller's local date. Numberify removes units from monetary results.
    pub fn query(&self, sql: &str, today: &str, numberify: bool) -> Result<Table, Error> {
        query_limit::check(sql)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            std::thread::scope(|scope| {
                std::thread::Builder::new()
                    .stack_size(16 * 1024 * 1024)
                    .spawn_scoped(scope, || self.run_query(sql, today, numberify))
                    .map_err(|err| Error::Query(format!("could not start BQL: {err}")))?
                    .join()
                    .map_err(|_| Error::Query("BQL thread failed".into()))?
            })
        }
        #[cfg(target_arch = "wasm32")]
        self.run_query(sql, today, numberify)
    }

    fn run_query(&self, sql: &str, today: &str, numberify: bool) -> Result<Table, Error> {
        let mut entries = std::borrow::Cow::Borrowed(self.0.entries());
        if cfg!(windows) {
            for d in entries.to_mut() {
                d.source.filename = disk::native(&d.source.filename).into();
                match &mut d.entry {
                    Entry::Document { filename, .. } => *filename = disk::native(filename),
                    Entry::Transaction(tx) => {
                        for p in &mut tx.postings {
                            if let Some(s) = &mut p.source {
                                s.filename = disk::native(&s.filename).into()
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut out = query::execute_with(
            sql,
            &entries,
            self.0.options(),
            date(today)?,
            self.0.prices(),
        )
        .map_err(|e| Error::Query(format!("{} at {}: {}", e.kind, e.pos, e.message)))?;
        if numberify {
            numberify_columns(&mut out)?
        }
        let ctx = &self.0.options().dcontext;
        let (text, csv) = out.render(ctx).map_err(|e| Error::Query(e.to_string()))?;
        Ok(Table {
            text,
            csv,
            columns: out
                .columns
                .into_iter()
                .map(|c| Column {
                    name: c.name,
                    datatype: c.datatype,
                })
                .collect(),
            rows: out
                .rows
                .iter()
                .map(|r| r.iter().map(convert::cell).collect())
                .collect(),
        })
    }
    /// Show the selected directive and affected balances immediately before and after it.
    pub fn context(&self, file: &str, line: i64) -> Result<String, Error> {
        let entries = self.0.entries();
        let (i, d) = entries
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                disk::native(&d.source.filename) == disk::native(file.trim_start_matches(r"\\?\"))
                    && d.source.line <= line
            })
            .max_by_key(|(_, d)| d.source.line)
            .ok_or(Error::Index)?;
        let affected = superbean_booking::realization::postings_by_account(std::slice::from_ref(d));
        let balances = |end| -> Result<String, Error> {
            let tree = superbean_booking::realization::realize(&entries[..end], [])
                .map_err(Failure::Decimal)?;
            let mut result = String::new();
            for a in affected.keys() {
                let lots = tree.get(a).map(|n| &n.balance);
                for p in lots.into_iter().flat_map(|b| b.iter()) {
                    result.push_str(&format!("{a}  {} {}", p.units.number, p.units.currency));
                    if let Some(c) = &p.cost {
                        result.push_str(&format!(" {{{} {}}}", c.number, c.currency));
                    }
                    result.push('\n');
                }
            }
            Ok(result)
        };
        let booked = query::execute("PRINT", std::slice::from_ref(d), self.0.options(), d.date)
            .map_err(|e| Error::Query(e.message))?
            .text(&self.0.options().dcontext);
        Ok(format!(
            "Location: {file}:{}\nBalances before transaction\n{}\n{booked}\nBalances after transaction\n{}",
            d.source.line,
            balances(i)?,
            balances(i + 1)?
        ))
    }
    /// Open directives for accounts that have none, at the date of first use.
    pub fn missing_opens(&self) -> String {
        engine::ops::missing_opens(self.0.entries(), self.0.unresolved())
            .iter()
            .map(|(date, account)| format!("{date} open {account}\n"))
            .collect()
    }
}
fn numberify_columns(out: &mut query::Output) -> Result<(), Error> {
    for i in (0..out.columns.len()).rev() {
        let mut currencies = std::collections::BTreeSet::new();
        let values = out
            .rows
            .iter()
            .map(|row| {
                let mut m = std::collections::BTreeMap::<String, superbean_types::Decimal>::new();
                let mut add = |a: &superbean_types::Amount| -> Result<(), Error> {
                    let c = a.currency.to_string();
                    currencies.insert(c.clone());
                    let n = match m.get(&c) {
                        Some(n) => n.add(&a.number).map_err(Failure::Decimal)?,
                        None => a.number.clone(),
                    };
                    m.insert(c, n);
                    Ok(())
                };
                match &row[i] {
                    V::Amount(a) => add(a)?,
                    V::Position(p) => add(&p.units)?,
                    V::Inventory(inv) => {
                        for p in inv.iter() {
                            add(&p.units)?
                        }
                    }
                    _ => {}
                }
                Ok(m)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        if currencies.is_empty() {
            continue;
        }
        let name = out.columns[i].name.clone();
        out.columns.splice(
            i..=i,
            currencies.iter().map(|c| query::Column {
                name: format!("{name} ({c})"),
                datatype: "Decimal".into(),
            }),
        );
        for (row, m) in out.rows.iter_mut().zip(values) {
            row.splice(
                i..=i,
                currencies
                    .iter()
                    .map(|c| m.get(c).cloned().map_or(V::Null, V::Dec)),
            );
        }
    }
    Ok(())
}
/// Align amounts without changing the original line ending policy.
pub fn format(text: &str, options: FormatOptions) -> String {
    syntax::format_ledger(text, options)
}
/// Directive operation.
pub enum Change {
    /// Insert before index, or append at count.
    Insert(String),
    /// Replace indexed directive.
    Replace(String),
    /// Remove indexed directive.
    Delete,
}
impl Edit {
    /// Reject stale edits and invalid UTF-8 boundaries.
    pub fn apply(&self, current: &str) -> Result<String, Error> {
        if Sha256::digest(current.as_bytes())[..] != self.hash {
            return Err(Error::Changed);
        }
        let range = usize::try_from(self.start).map_err(|_| Error::Index)?
            ..usize::try_from(self.end).map_err(|_| Error::Index)?;
        current.get(range.clone()).ok_or(Error::Index)?;
        let mut s = current.to_owned();
        s.replace_range(range, &self.text);
        Ok(s)
    }
}
/// Prepare an edit on one file by parsed directive index.
pub fn edit(text: &str, index: usize, change: Change) -> Result<Edit, Error> {
    let p = syntax::parse_for_edit("", text.as_bytes(), Default::default());
    prepare(&p, index, change, String::new())
}
fn prepare(
    p: &syntax::ParseResult,
    index: usize,
    change: Change,
    filename: String,
) -> Result<Edit, Error> {
    let e = match &change {
        Change::Insert(s) => syntax::insert_directive(p, index, s),
        Change::Replace(s) => syntax::replace_directive(p, index, s),
        Change::Delete => syntax::delete_directive(p, index),
    }
    .map_err(|_| Error::Index)?;
    draft::validate_edit(p, index, &e, &change)?;
    Ok(edit_result(e, filename))
}
fn edit_result(e: syntax::DirectiveEdit, filename: String) -> Edit {
    Edit {
        filename,
        start: e.range.start as u64,
        end: e.range.end as u64,
        text: e.new_text,
        hash: e.original_sha256.to_vec(),
    }
}
/// Print one parsed directive.
pub fn print_directive(text: &str, index: usize) -> Result<String, Error> {
    let p = syntax::parse("", text.as_bytes(), Default::default());
    syntax::print_directive(
        p.directives.get(index).ok_or(Error::Index)?,
        &p.options.dcontext,
    )
    .map_err(|_| Error::Print)
}
/// Show tokens or parser output and diagnostics.
pub fn inspect(text: &str, lex: bool) -> String {
    let p = syntax::parse("", text.as_bytes(), Default::default());
    if lex {
        p.tree
            .tokens
            .iter()
            .filter(|t| t.kind != syntax::Kind::Space)
            .map(|t| {
                let raw = String::from_utf8_lossy(
                    &p.tree.bytes[t.span.start as usize..t.span.end as usize],
                );
                let (name, line) = match t.kind {
                    syntax::Kind::Newline => ("EOL".to_string(), t.line + 1),
                    syntax::Kind::Date(_) => ("DATE".to_string(), t.line),
                    syntax::Kind::Keyword => (raw.to_uppercase(), t.line),
                    _ => (format!("{:?}", t.kind).to_uppercase(), t.line),
                };
                format!(
                    "{name:<16}{line:>3} b'{}'\n",
                    raw.replace('\n', "\\n").replace('\r', "\\r")
                )
            })
            .collect()
    } else {
        format!("{:#?}\n{:#?}\n", p.directives, p.diagnostics)
    }
}

#[cfg(test)]
thread_local! {static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };}
#[test]
fn safe_9_diagnostic_pages_index_once() {
    for n in [10000, 100000] {
        let s = load_text(&"2000-01-01 open Assets:A\n".repeat(n + 1)).unwrap();
        assert_eq!(s.0.errors().len(), n);
        VISITS.set(0);
        for i in (0..n).rev().step_by(1000) {
            assert_eq!(s.errors(i, 1)[0].directive_index, Some(i as u64 + 1));
            assert!(VISITS.get() <= n + 1, "{} visits for {n}", VISITS.get());
        }
        assert_eq!(VISITS.get(), n + 1);
    }
}

#[cfg(test)]
thread_local! {static PAGE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };}
#[test]
fn safe_9_repeated_pages_share_work() {
    let s=load_text("2000-01-01 open Assets:A\n2000-01-01 open Assets:B\n2000-01-01 price CAD 1 USD\n2000-01-01 price EUR 2 USD\n").unwrap();
    PAGE_VISITS.set(0);
    for _ in 0..3 {
        assert_eq!(s.accounts(None, true, 1, 1).unwrap()[0].account, "Assets:A");
        assert_eq!(s.prices(1, 1)[0].base, "EUR");
    }
    assert_eq!(PAGE_VISITS.get(), 3);
}
