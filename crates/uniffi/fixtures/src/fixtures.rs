use superbean_conformance::{Canonical, amount, cost, position, validate_accounts};
use superbean_engine::{Child, FileData, FileSource, Memory, PluginRunner, Request, load};
use superbean_query::{
    QueryValue, execute,
    parser::{self, Statement},
};
use superbean_syntax::{Limits, parse};
use superbean_types::{Date, Directive, Options};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    time::{Instant, UNIX_EPOCH},
};

fn files(root: &Path, extension: &str) -> io::Result<BTreeSet<PathBuf>> {
    fn visit(
        root: &Path,
        dir: &Path,
        extension: &str,
        result: &mut BTreeSet<PathBuf>,
    ) -> io::Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            if item.file_type()?.is_dir() {
                visit(root, &path, extension, result)?;
            } else if path.extension().is_some_and(|ext| ext == extension) {
                result.insert(path.strip_prefix(root).unwrap().into());
            }
        }
        Ok(())
    }
    let mut result = BTreeSet::new();
    visit(root, root, extension, &mut result)?;
    Ok(result)
}

pub fn fixture_files(root: &Path) -> Result<BTreeSet<PathBuf>, String> {
    let ledgers = files(&root.join("ledgers"), "bean").map_err(|e| e.to_string())?;
    let expected = files(&root.join("expected"), "json").map_err(|e| e.to_string())?;
    if ledgers.is_empty() {
        return Err("No ledger fixtures".into());
    }
    let snapshots: BTreeSet<_> = ledgers.iter().map(|f| f.with_extension("json")).collect();
    if snapshots != expected {
        let missing: Vec<_> = snapshots.difference(&expected).collect();
        let extra: Vec<_> = expected.difference(&snapshots).collect();
        return Err(format!(
            "Fixture snapshot paths differ (missing {missing:?}, extra {extra:?})"
        ));
    }
    Ok(ledgers)
}

pub fn compared(mut result: Value) -> Value {
    let Some(errors) = result.get_mut("errors").and_then(Value::as_array_mut) else {
        return result;
    };
    if let Some(error) = errors.iter().find(|error| {
        matches!(
            error["class"].as_str(),
            Some("LexerError" | "ParserSyntaxError")
        )
    }) {
        return json!([
            error["file"],
            error["line"],
            error["class"],
            result["directives"]
        ]);
    }
    for error in errors {
        if let Some(fields) = error.as_object_mut() {
            fields.remove("message");
        }
    }
    if let Some(queries) = result.get_mut("queries").and_then(Value::as_array_mut) {
        for query in queries {
            if query["ordered"] != true
                && let Some(rows) = query.get_mut("rows").and_then(Value::as_array_mut)
            {
                rows.sort_by_cached_key(Value::to_string);
            }
        }
    }
    result
}

struct Disk<'a>(&'a Path);
impl Disk<'_> {
    fn path(&self, path: &str) -> io::Result<PathBuf> {
        let path = Path::new(path).canonicalize()?;
        if !path.starts_with(self.0) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Path outside the fixture root",
            ));
        }
        Ok(path)
    }
}
impl FileSource for Disk<'_> {
    fn read(&self, path: &str) -> Result<FileData, String> {
        let read = || -> io::Result<_> {
            let path = self.path(path)?;
            let time = fs::metadata(&path)?.modified()?;
            let modified_ns = time.duration_since(UNIX_EPOCH).map_or_else(
                |e| -(e.duration().as_nanos() as i128),
                |d| d.as_nanos() as i128,
            );
            Ok(FileData {
                bytes: fs::read(path)?,
                modified_ns,
            })
        };
        read().map_err(|e| e.to_string())
    }
    fn list(&self, path: &str) -> Result<Vec<Child>, String> {
        let list = || -> io::Result<_> {
            fs::read_dir(self.path(path)?)?
                .map(|item| {
                    let item = item?;
                    Ok(Child {
                        name: item
                            .file_name()
                            .into_string()
                            .map_err(|_| io::Error::other("Non UTF-8 filename"))?,
                        directory: item.path().is_dir(),
                    })
                })
                .collect()
        };
        list().map_err(|e| e.to_string())
    }
    fn exists(&self, path: &str) -> Result<bool, String> {
        match self.path(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn relative_path(path: &str, root: &Path) -> String {
    let path = Path::new(path);
    if !path.is_absolute() {
        return path.to_string_lossy().into_owned();
    }
    let shared = root
        .components()
        .zip(path.components())
        .take_while(|(a, b)| a == b)
        .count();
    let mut relative = PathBuf::new();
    for _ in shared..root.components().count() {
        relative.push("..");
    }
    relative.extend(path.components().skip(shared));
    if relative.as_os_str().is_empty() {
        ".".into()
    } else {
        relative.to_string_lossy().into_owned()
    }
}

fn query_value(v: &QueryValue, canonical: &Canonical<'_>, root: &Path) -> Value {
    use QueryValue as V;
    let encode = |v| query_value(v, canonical, root);
    let field = |k: &String, v: &V| {
        let value = match (k.as_str(), v) {
            ("filename", V::Str(s)) => json!(relative_path(s, root)),
            _ => query_value(v, canonical, root),
        };
        (k.clone(), value)
    };
    match v {
        V::Null => Value::Null,
        V::Bool(b) => json!(b),
        V::Str(s) => json!(s),
        V::Int(n) => json!(n.to_string()),
        V::BigInt(n) => json!(n.to_string()),
        V::Dec(n) => json!(n.to_string()),
        V::Date(d) => json!(d.to_string()),
        V::Amount(a) => amount(a),
        V::Cost(c) => cost(c),
        V::Position(p) => position(p),
        V::Inventory(lots) => superbean_conformance::inventory(lots),
        V::Set(items) | V::FrozenSet(items) => json!(items),
        V::List(items) | V::Tuple(items) => Value::Array(items.iter().map(encode).collect()),
        V::Entry(entry) => canonical.booked_directive(entry),
        V::Posting(posting) => canonical.booked_posting(posting),
        V::OrderedDict(items) => items.iter().map(|(k, v)| field(k, v)).collect(),
        V::Dict(items) => items.iter().map(|(k, v)| field(k, v)).collect(),
        V::Booking(b) => json!(b),
        V::Interval(months, days, monday) => {
            let mut parts: Vec<_> = [
                ("years", months / 12),
                ("months", months % 12),
                ("days", *days),
            ]
            .into_iter()
            .filter(|(_, value)| *value != 0)
            .map(|(name, value)| format!("{name}={value:+}"))
            .collect();
            if *monday {
                parts.push("weekday=MO(-1)".into());
            }
            json!(format!("relativedelta({})", parts.join(", ")))
        }
    }
}

fn query(
    sql: &str,
    entries: &[Directive],
    options: &Options,
    canonical: &Canonical<'_>,
    root: &Path,
) -> Value {
    let ordered = match parser::parse(sql) {
        Err(error) => return json!({"sql": sql, "error": error.kind}),
        Ok(Statement::Select(select)) => !select.order_by.is_empty(),
        Ok(_) => false,
    };
    let today = Date::new(2020, 1, 1).unwrap();
    match execute(sql, entries, options, today) {
        Err(error) => json!({ "sql": sql, "ordered": ordered, "error": error.kind }),
        Ok(output) => {
            let columns: Vec<_> = output
                .columns
                .iter()
                .map(|c| json!([c.name, c.datatype]))
                .collect();
            let rows: Vec<_> = output
                .rows
                .iter()
                .map(|row| {
                    Value::Array(
                        row.iter()
                            .zip(&output.columns)
                            .map(|(value, column)| match (column.name.as_str(), value) {
                                ("filename" | "location", QueryValue::Str(s)) => {
                                    json!(relative_path(s, root))
                                }
                                _ => query_value(value, canonical, root),
                            })
                            .collect(),
                    )
                })
                .collect();
            json!({"sql": sql, "ordered": ordered, "columns": columns, "rows": rows})
        }
    }
}

#[derive(Serialize)]
struct Failure {
    fixture: PathBuf,
    mode: &'static str,
    #[serde(flatten)]
    difference: Difference,
}

#[derive(Serialize)]
pub(super) struct Difference {
    pub(super) pointer: String,
    pub(super) expected: Option<String>,
    pub(super) actual: Option<String>,
}

pub(super) fn first_difference(expected: &Value, actual: &Value) -> Difference {
    let (mut expected, mut actual) = (Some(expected), Some(actual));
    let mut pointer = String::new();
    loop {
        match (expected, actual) {
            (Some(Value::Object(e)), Some(Value::Object(a))) => {
                let names: BTreeSet<_> = e.keys().chain(a.keys()).collect();
                let Some(key) = names.into_iter().find(|&k| e.get(k) != a.get(k)) else {
                    break;
                };
                pointer.push('/');
                pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
                (expected, actual) = (e.get(key), a.get(key));
            }
            (Some(Value::Array(e)), Some(Value::Array(a))) => {
                let index = e
                    .iter()
                    .zip(a)
                    .position(|(e, a)| e != a)
                    .unwrap_or_else(|| e.len().min(a.len()));
                pointer.push('/');
                pointer.push_str(&index.to_string());
                (expected, actual) = (e.get(index), a.get(index));
            }
            _ => break,
        }
    }
    let preview = |value: Option<&Value>| {
        value.map(|value| {
            let text = value.to_string();
            let Some((end, _)) = text.char_indices().nth(240) else {
                return text;
            };
            format!("{}…", &text[..end])
        })
    };
    Difference {
        pointer,
        expected: preview(expected),
        actual: preview(actual),
    }
}

#[derive(Serialize)]
struct Report {
    ledgers: usize,
    comparisons: usize,
    queries: usize,
    raw_differences: usize,
    failures: Vec<Failure>,
    external_plugin_load_ms: Vec<Timing>,
    load_10000_ms: f64,
}

#[derive(Serialize)]
struct Timing {
    fixture: PathBuf,
    ms: f64,
}

fn time_ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn check(report: &mut Report, path: &Path, mode: &'static str, expected: Value, actual: Value) {
    report.comparisons += 1;
    report.raw_differences += usize::from(expected != actual);
    let expected = compared(expected);
    let actual = compared(actual);
    if expected != actual {
        report.failures.push(Failure {
            fixture: path.to_owned(),
            mode,
            difference: first_difference(&expected, &actual),
        });
    }
}

fn load_request(path: &Path, root: &Path) -> Result<Request, String> {
    Ok(Request::new(
        path.to_str().ok_or("Fixture path must be UTF-8")?,
        [root.to_str().ok_or("Fixture root must be UTF-8")?],
    ))
}

fn benchmark(root: &Path) -> Result<f64, String> {
    let source = b"2000-01-01 open Assets:A USD\n2000-01-01 open Equity:B USD\n";
    let mut ledger = source.to_vec();
    for _ in 0..10_000 {
        ledger.extend_from_slice(
            b"2000-01-02 * \"Test\"\n  Assets:A 1.00 USD\n  Equity:B -1.00 USD\n",
        );
    }
    let file = root.join("benchmark.bean");
    let request = load_request(&file, root)?;
    let source = Memory([(file.to_string_lossy().into_owned(), ledger)].into());
    let start = Instant::now();
    let snapshot = load(request, &source, None).map_err(|e| format!("{e:?}"))?;
    let elapsed = time_ms(start);
    if snapshot.entries().len() != 10_002 || !snapshot.errors().is_empty() {
        return Err("Unexpected result for 10,000-transaction ledger".into());
    }
    Ok(elapsed)
}

pub fn run(root: &Path, runner: &dyn PluginRunner) -> Result<String, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut fixtures: Vec<_> = fixture_files(&root)?.into_iter().collect();
    if let Some(seed) = std::env::var_os("SUPERBEAN_FIXTURE_ORDER") {
        use std::hash::{DefaultHasher, Hash, Hasher};
        fixtures.sort_by_cached_key(|path| {
            let mut h = DefaultHasher::new();
            (path, &seed).hash(&mut h);
            h.finish()
        });
    }
    let mut report = Report {
        ledgers: fixtures.len(),
        comparisons: 0,
        queries: 0,
        raw_differences: 0,
        failures: Vec::new(),
        external_plugin_load_ms: Vec::new(),
        load_10000_ms: 0.0,
    };
    for path in fixtures {
        let result = |detail: String| format!("{}: {detail}", path.display());
        let file = root.join("ledgers").join(&path);
        let bytes = fs::read(&file).map_err(|e| result(e.to_string()))?;
        let reference = root.join("expected").join(&path).with_extension("json");
        let expected: Value =
            serde_json::from_slice(&fs::read(reference).map_err(|e| result(e.to_string()))?)
                .map_err(|e| result(e.to_string()))?;
        let canonical = Canonical::new(&file);
        let mut parsed = parse(
            file.to_str().ok_or("Fixture path must be UTF-8")?,
            &bytes,
            Limits::default(),
        );
        validate_accounts(&mut parsed);
        check(
            &mut report,
            &path,
            "parse",
            expected["parse"].clone(),
            canonical.parsed_file(&parsed),
        );

        parsed.directives.sort_by_key(|d| d.sort_key());
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        parsed.diagnostics.extend(booked.diagnostics);
        let actual = canonical
            .booked(
                "book",
                &booked.directives,
                &parsed.diagnostics,
                &parsed.options,
                superbean_engine::long_string_option(&parsed).as_deref(),
                &booked.unresolved,
            )
            .map_err(&result)?;
        check(&mut report, &path, "book", expected["book"].clone(), actual);

        let request = load_request(&file, &root)?;
        let start = Instant::now();
        let snapshot =
            load(request, &Disk(&root), Some(runner)).map_err(|e| result(format!("{e:?}")))?;
        if path.starts_with("external") {
            report.external_plugin_load_ms.push(Timing {
                fixture: path.clone(),
                ms: time_ms(start),
            });
        }
        let mut actual = canonical
            .booked(
                "load",
                snapshot.entries(),
                snapshot.errors(),
                snapshot.options(),
                snapshot.long_string_option(),
                snapshot.unresolved(),
            )
            .map_err(&result)?;

        if path.starts_with("bql") {
            let queries = expected["load"]["queries"]
                .as_array()
                .ok_or_else(|| result("No query array".into()))?;
            // The baseline sends the literal query text to beanquery.
            let ledger = std::str::from_utf8(&bytes).map_err(|e| result(e.to_string()))?;
            let sql: Vec<_> = ledger
                .lines()
                .filter(|line| line.contains(" query "))
                .map(|line| {
                    line.split('"')
                        .nth(3)
                        .ok_or_else(|| result("Malformed query fixture".into()))
                })
                .collect::<Result<_, _>>()?;
            if queries.len() != sql.len() {
                return Err(result("Query count differs from baseline".into()));
            }
            report.queries += sql.len();
            let directory = file
                .parent()
                .ok_or_else(|| result("Missing entry directory".into()))?;
            actual["queries"] = Value::Array(
                sql.into_iter()
                    .map(|sql| {
                        query(
                            sql,
                            snapshot.entries(),
                            snapshot.options(),
                            &canonical,
                            directory,
                        )
                    })
                    .collect(),
            );
        }
        check(&mut report, &path, "load", expected["load"].clone(), actual);
    }
    report.load_10000_ms = benchmark(&root)?;
    serde_json::to_string(&report).map_err(|e| e.to_string())
}
