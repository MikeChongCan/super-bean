//! Command line entry points.
use beancore_api as api;
use chrono::{Local, NaiveDate};
use clap::{Parser, Subcommand};
use std::{
    fs,
    io::{self, BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Parser)]
#[command(version, propagate_version = true)]
struct Cli {
    /// Restrict input files to these directories. Repeat for multiple roots.
    #[arg(long, global = true, value_name = "DIR")]
    root: Vec<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Validate a ledger.
    Check {
        file: PathBuf,
        #[arg(short, long)]
        verbose: bool,
        #[arg(short = 'C', long)]
        no_cache: bool,
        #[arg(long)]
        cache_filename: Option<PathBuf>,
        #[arg(short, long)]
        auto: bool,
        #[arg(long)]
        json: bool,
    },
    /// Align amounts.
    Format {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(short, long, conflicts_with = "in_place")]
        output: Option<PathBuf>,
        #[arg(short, long)]
        in_place: bool,
        #[arg(short = 'w', long)]
        prefix_width: Option<usize>,
        #[arg(short = 'W', long)]
        num_width: Option<usize>,
        #[arg(short = 'c', long)]
        currency_column: Option<usize>,
    },
    /// Run BQL or start a prompt.
    Query {
        file: PathBuf,
        query: Vec<String>,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(short,long,value_parser=["text","csv","beancount"])]
        format: Option<String>,
        #[arg(short = 'm', long)]
        numberify: bool,
        #[arg(short = 'q', long)]
        no_errors: bool,
    },
    /// Inspect ledger input.
    Doctor {
        #[command(subcommand)]
        action: Doctor,
    },
    /// Generate a sample ledger.
    Example {
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, default_value = "2025-01-01", alias = "date-begin")]
        start: NaiveDate,
        #[arg(long, default_value = "2025-12-31", alias = "date-end")]
        end: NaiveDate,
    },
}
#[derive(Subcommand)]
enum Doctor {
    Lex { file: PathBuf },
    Parse { file: PathBuf },
    Context { file: PathBuf, location: String },
    MissingOpen { file: PathBuf },
}
type Result<T> = std::result::Result<T, (u8, String)>;
fn fail(e: impl std::fmt::Display) -> (u8, String) {
    (1, e.to_string())
}
fn api_error(e: api::Error) -> (u8, String) {
    fail(format!("{e:?}"))
}
fn usage(s: &str) -> (u8, String) {
    (2, s.into())
}
fn output_error(e: io::Error) -> (u8, String) {
    if e.kind() == io::ErrorKind::BrokenPipe {
        (141, String::new())
    } else {
        fail(e)
    }
}
fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command, cli.root) {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, msg)) => {
            if !msg.is_empty()
                && let Err(e) = writeln!(io::stderr(), "{msg}")
            {
                return ExitCode::from(output_error(e).0);
            }
            ExitCode::from(code)
        }
    }
}

struct Source {
    disk: api::Disk,
    entry: String,
    auto: bool,
}
impl api::FileSource for Source {
    fn read(&self, p: &str) -> std::result::Result<api::FileData, String> {
        let mut f = self.disk.read(p)?;
        if self.auto && p == self.entry {
            f.bytes
                .extend_from_slice(b"\nplugin \"beancount.plugins.auto\"\n")
        }
        Ok(f)
    }
    fn list(&self, p: &str) -> std::result::Result<Vec<api::Child>, String> {
        self.disk.list(p)
    }
    fn listing(&self, path: &str) -> std::result::Result<api::Listing, String> {
        self.disk.listing(path)
    }
    fn exists(&self, p: &str) -> std::result::Result<bool, String> {
        self.disk.exists(p)
    }
}
fn load(file: &Path, auto: bool, roots: &[PathBuf]) -> Result<api::Snapshot> {
    let p = file.canonicalize().map_err(fail)?;
    let disk = if roots.is_empty() {
        api::Disk::unrestricted()
    } else {
        api::Disk::new(roots.to_vec()).map_err(api_error)?
    };
    let req = disk.request(&p).map_err(api_error)?;
    let source = Source {
        disk,
        entry: req.file.clone(),
        auto,
    };
    #[cfg(feature = "python")]
    let worker = beancore_python::Runner::new(
        std::env::current_exe()
            .map_err(fail)?
            .with_file_name(format!("beancore-worker{}", std::env::consts::EXE_SUFFIX)),
        vec![],
        std::time::Duration::from_secs(30),
    );
    #[cfg(feature = "python")]
    let runner = Some(&worker as &dyn api::PluginRunner);
    #[cfg(not(feature = "python"))]
    let runner = None;
    let result = api::load_ledger(req, &source, runner).map_err(api_error);
    #[cfg(feature = "python")]
    io::stderr()
        .write_all(&worker.take_output())
        .map_err(output_error)?;
    result
}
fn report(s: &api::Snapshot, json: bool) -> Result<bool> {
    let errors = s.errors(0, usize::MAX);
    if json {
        let rows: Vec<_> = errors
            .iter()
            .map(|e| serde_json::json!({"filename":e.filename,"lineno":e.line,"message":e.message}))
            .collect();
        writeln!(io::stdout(), "{}", serde_json::json!({"errors":rows})).map_err(output_error)?
    } else {
        for e in &errors {
            writeln!(io::stderr(), "{}:{}: {}\n", e.filename, e.line, e.message)
                .map_err(output_error)?
        }
    }
    Ok(!errors.is_empty())
}
fn atomic(path: &Path, old: Option<&[u8]>, bytes: &[u8]) -> Result<()> {
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new("."))).map_err(fail)?;
    tmp.write_all(bytes).map_err(fail)?;
    if let Some(old) = old {
        tmp.as_file()
            .set_permissions(fs::metadata(path).map_err(fail)?.permissions())
            .map_err(fail)?;
        tmp.as_file().sync_all().map_err(fail)?;
        if fs::read(path).map_err(fail)? != old {
            return Err(fail("file changed during formatting"));
        }
        tmp.persist(path).map_err(fail)?;
    } else {
        tmp.persist_noclobber(path).map_err(fail)?;
    }
    Ok(())
}
fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    if !b.try_exists()? {
        return Ok(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (a, b) = (fs::metadata(a)?, fs::metadata(b)?);
        Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(a.canonicalize()? == b.canonicalize()?)
    }
}
fn check_query_output(
    snapshot: &api::Snapshot,
    file: &Path,
    path: &Path,
    loaded: bool,
) -> Result<()> {
    if path == file || file.try_exists().map_err(fail)? && same_file(file, path).map_err(fail)? {
        return Err(fail("query output would overwrite an input ledger"));
    }
    if loaded && path.try_exists().map_err(fail)? {
        for input in snapshot.input_files() {
            if same_file(&input, path).map_err(fail)? {
                return Err(fail("query output would overwrite an input ledger"));
            }
        }
    }
    Ok(())
}
fn run(cmd: Cmd, roots: Vec<PathBuf>) -> Result<()> {
    if !roots.is_empty() {
        let disk = api::Disk::new(roots.clone()).map_err(api_error)?;
        let check = |path: &Path| disk.request(path).map(|_| ()).map_err(api_error);
        match &cmd {
            Cmd::Check {
                file,
                cache_filename,
                ..
            } => {
                check(file)?;
                if let Some(cache) = cache_filename
                    && cache.exists()
                {
                    check(cache)?;
                }
            }
            Cmd::Format { files, output, .. } => {
                if let Some(target) = output
                    && target != Path::new("-")
                    && target.try_exists().map_err(fail)?
                {
                    check(target)?;
                }
                for file in files {
                    if file != Path::new("-") {
                        check(file)?;
                    }
                }
            }
            Cmd::Doctor { action } => match action {
                Doctor::Lex { file }
                | Doctor::Parse { file }
                | Doctor::Context { file, .. }
                | Doctor::MissingOpen { file } => check(file)?,
            },
            Cmd::Query { file, .. } => check(file)?,
            Cmd::Example { .. } => {}
        }
    }
    if let Cmd::Doctor { action } = &cmd {
        let file = match action {
            Doctor::Lex { file }
            | Doctor::Parse { file }
            | Doctor::Context { file, .. }
            | Doctor::MissingOpen { file } => file,
        };
        if !file.exists() {
            return Err(usage("ledger does not exist"));
        }
    }
    match cmd {
        Cmd::Check {
            file,
            verbose,
            auto,
            json,
            no_cache,
            cache_filename,
        } => {
            let start = std::time::Instant::now();
            let cache = cache_filename
                .filter(|_| !no_cache && !auto && file.is_file())
                .and_then(|path| {
                    let bytes = fs::read(&file).ok()?;
                    let key = api::validation_key(&bytes)?;
                    let old = fs::read(&path).ok();
                    Some((path, bytes, key, old))
                });
            let bad = if let Some((path, bytes, key, old)) = cache {
                if old.as_deref() == Some(key.as_bytes()) {
                    if json {
                        writeln!(io::stdout(), "{{\"errors\":[]}}").map_err(output_error)?
                    }
                    false
                } else {
                    let s = load(&file, false, &roots)?;
                    let bad = report(&s, json)?;
                    if !bad
                        && old
                            .as_ref()
                            .is_none_or(|b| b.starts_with(b"beancore-check "))
                        && fs::read(&file).map_err(fail)? == bytes
                        && let Err((_, message)) = atomic(&path, old.as_deref(), key.as_bytes())
                    {
                        writeln!(io::stderr(), "cache: {message}").map_err(output_error)?
                    }
                    bad
                }
            } else {
                report(&load(&file, auto, &roots)?, json)?
            };
            if verbose {
                writeln!(io::stderr(), "load: {:?}", start.elapsed()).map_err(output_error)?
            }
            if bad {
                return Err(fail(""));
            }
        }
        Cmd::Format {
            files,
            output,
            in_place,
            prefix_width,
            num_width,
            currency_column,
        } => {
            if files.len() > 1 && !in_place {
                return Err(usage("multiple files require --in-place"));
            }
            for file in files {
                let dest = if in_place && file != Path::new("-") {
                    Some(file.canonicalize().map_err(|e| (2, e.to_string()))?)
                } else {
                    output.clone()
                };
                let target = dest.as_deref().filter(|p| *p != Path::new("-"));
                let before = target
                    .map(|p| match fs::read(p) {
                        Ok(b) => Ok(Some(b)),
                        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                        Err(e) => Err((2, e.to_string())),
                    })
                    .transpose()?
                    .flatten();
                let mut input = if in_place && file != Path::new("-") {
                    String::from_utf8(before.clone().ok_or_else(|| usage("file not found"))?)
                        .map_err(fail)?
                } else if file == Path::new("-") {
                    if in_place {
                        return Err(usage("stdin has no file"));
                    }
                    io::read_to_string(io::stdin()).map_err(fail)?
                } else {
                    fs::read_to_string(&file).map_err(|e| (2, e.to_string()))?
                }
                .replace("\r\n", "\n")
                .replace('\r', "\n");
                if !input.is_empty() && !input.ends_with('\n') {
                    input.push('\n')
                }
                let formatted = api::format(
                    &input,
                    api::FormatOptions {
                        prefix_width,
                        num_width,
                        currency_column,
                    },
                );
                if let Some(p) = target {
                    atomic(p, before.as_deref(), formatted.as_bytes())?
                } else {
                    write!(io::stdout(), "{formatted}").map_err(output_error)?
                }
            }
        }
        Cmd::Query {
            file,
            query,
            output,
            format,
            numberify,
            no_errors,
        } => {
            let loaded = file.try_exists().map_err(fail)?;
            let s = if !loaded {
                if !no_errors {
                    writeln!(io::stderr(), "No such file: {}", file.display())
                        .map_err(output_error)?
                }
                api::load_text("").map_err(api_error)?
            } else {
                load(&file, false, &roots)?
            };
            if !no_errors {
                report(&s, false)?;
            }
            let fmt = format.as_deref().unwrap_or_else(|| {
                match output.as_ref().and_then(|p| p.extension()?.to_str()) {
                    Some("csv") => "csv",
                    Some("bean" | "beancount") => "beancount",
                    _ => "text",
                }
            });
            let target = output.filter(|p| p != Path::new("-"));
            let mut temp = if let Some(path) = &target {
                check_query_output(&s, &file, path, loaded)?;
                let tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))
                    .map_err(fail)?;
                if path.try_exists().map_err(fail)? {
                    tmp.as_file()
                        .set_permissions(fs::metadata(path).map_err(fail)?.permissions())
                        .map_err(fail)?;
                }
                Some(tmp)
            } else {
                None
            };
            let mut stdout = io::stdout();
            let writer: &mut dyn Write = match &mut temp {
                Some(t) => t,
                None => &mut stdout,
            };
            let mut executed = false;
            let mut execute = |sql: &str| -> Result<()> {
                let t = s
                    .query(sql, &Local::now().date_naive().to_string(), numberify)
                    .map_err(api_error)?;
                if fmt == "beancount" && !t.columns.iter().any(|c| c.name == "ROW(*)") {
                    return Err(fail("beancount format requires PRINT"));
                }
                executed = true;
                writer
                    .write_all(if fmt == "csv" {
                        t.csv.as_bytes()
                    } else {
                        t.text.as_bytes()
                    })
                    .map_err(output_error)
            };
            if query.is_empty() {
                let stdin = io::stdin();
                let mut lines = stdin.lock().lines();
                loop {
                    if stdin.is_terminal() {
                        write!(io::stderr(), "bean> ").map_err(output_error)?
                    }
                    let Some(line) = lines.next() else { break };
                    let line = line.map_err(fail)?;
                    match line.trim() {
                        "" => continue,
                        "exit" | "quit" | ".exit" => break,
                        q => {
                            if let Err((code, e)) = execute(q) {
                                if target.is_some() || code == 141 {
                                    return Err((code, e));
                                }
                                writeln!(io::stderr(), "{e}").map_err(output_error)?
                            }
                        }
                    }
                }
            } else {
                execute(&query.join(" "))?
            }
            if !executed {
                return Ok(());
            }
            writer.flush().map_err(output_error)?;
            if let (Some(tmp), Some(path)) = (temp, target) {
                tmp.as_file().sync_all().map_err(fail)?;
                check_query_output(&s, &file, &path, loaded)?;
                tmp.persist(path).map_err(fail)?;
            }
        }
        Cmd::Doctor { action } => match action {
            Doctor::Lex { ref file } | Doctor::Parse { ref file } => write!(
                io::stdout(),
                "{}",
                api::inspect(
                    &fs::read_to_string(file).map_err(fail)?,
                    matches!(action, Doctor::Lex { .. })
                )
            )
            .map_err(output_error)?,
            Doctor::MissingOpen { file } => write!(
                io::stdout(),
                "{}",
                load(&file, false, &roots)?.missing_opens()
            )
            .map_err(output_error)?,
            Doctor::Context { file, location } => {
                let s = load(&file, false, &roots)?;
                let (name, line) = location
                    .rsplit_once(':')
                    .map_or((file.as_path(), location.as_str()), |(p, l)| {
                        (Path::new(p), l)
                    });
                let path = name.canonicalize().map_err(fail)?;
                let n: i64 = line.parse().map_err(fail)?;
                write!(
                    io::stdout(),
                    "{}",
                    s.context(path.to_str().ok_or_else(|| fail("non-UTF-8 filename"))?, n)
                        .map_err(api_error)?
                )
                .map_err(output_error)?;
            }
        },
        Cmd::Example {
            mut seed,
            start,
            end,
        } => {
            if end < start {
                return Err(usage("end before start"));
            }
            writeln!(
                io::stdout(),
                "option \"title\" \"Household\"\noption \"operating_currency\" \"USD\""
            )
            .map_err(output_error)?;
            for a in [
                "Assets:Bank",
                "Equity:Opening",
                "Income:Salary",
                "Expenses:Rent",
                "Expenses:Groceries",
            ] {
                writeln!(io::stdout(), "{start} open {a} USD").map_err(output_error)?
            }
            writeln!(
                io::stdout(),
                "{start} * \"Opening balance\"\n  Assets:Bank  2500.00 USD\n  Equity:Opening"
            )
            .map_err(output_error)?;
            let mut day = start;
            loop {
                let i = (day - start).num_days();
                if i % 30 == 0 {
                    writeln!(io::stdout(),
                        "\n{day} * \"Salary\"\n  Assets:Bank  3200.00 USD\n  Income:Salary\n\n{day} * \"Rent\"\n  Expenses:Rent  1250.00 USD\n  Assets:Bank"
                    ).map_err(output_error)?
                }
                if i % 7 == 0 {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    writeln!(io::stdout(),
                        "\n{day} * \"Market\" \"Groceries\"\n  Expenses:Groceries  {}.{:02} USD\n  Assets:Bank",
                        30 + seed % 80,
                        (seed / 80) % 100
                    ).map_err(output_error)?
                }
                if day == end {
                    break;
                }
                day = day.succ_opt().ok_or_else(|| usage("invalid date"))?
            }
        }
    }
    io::stdout().flush().map_err(output_error)
}
#[test]
fn refuses_changed_file() {
    let f = tempfile::NamedTempFile::new().unwrap();
    fs::write(f.path(), "new").unwrap();
    assert!(atomic(f.path(), Some(b"old"), b"formatted").is_err());
    assert_eq!(fs::read(f.path()).unwrap(), b"new")
}
