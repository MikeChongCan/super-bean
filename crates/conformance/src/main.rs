use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use superbean_conformance::{Canonical, validate_accounts};
use superbean_syntax::{Limits, parse};

#[derive(Deserialize)]
struct Request {
    file: PathBuf,
    mode: String,
    queries: Vec<String>,
}

fn respond(
    request: Request,
    runner: Option<&dyn superbean_engine::PluginRunner>,
) -> Result<Value, String> {
    if !matches!(request.mode.as_str(), "parse" | "book" | "load") {
        return Err(format!("unsupported mode: {}", request.mode));
    }
    if !request.queries.is_empty() {
        return Err("BQL is unsupported by the ledger comparison binary".into());
    }
    if !request.file.is_absolute() {
        return Err("file must be an absolute path".into());
    }
    if request.file.parent().is_none() {
        return Err("file must have a parent directory".into());
    }
    let file = request.file;

    let name = file.to_str().ok_or("file path must be UTF-8")?;
    let canonical = Canonical::new(&file);
    if request.mode == "load" {
        let disk = superbean_api::Disk::unrestricted();
        let req = disk.request(&file).map_err(|e| format!("{e:?}"))?;
        let entry = PathBuf::from(&req.file);
        let canonical = Canonical::new(&entry);
        let s = superbean_engine::load(req, &disk, runner).map_err(|e| format!("{e:?}"))?;
        return canonical.booked(
            "load",
            s.entries(),
            s.errors(),
            s.options(),
            s.long_string_option(),
            s.unresolved(),
        );
    }
    let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
    let mut result = parse(name, &bytes, Limits::default());
    validate_accounts(&mut result);
    if request.mode == "book" {
        result.directives.sort_by_key(|d| d.sort_key());
        let b = superbean_booking::book(&result.directives, &result.options);
        result.diagnostics.extend(b.diagnostics);
        return canonical.booked(
            "book",
            &b.directives,
            &result.diagnostics,
            &result.options,
            superbean_engine::long_string_option(&result).as_deref(),
            &b.unresolved,
        );
    }
    Ok(canonical.parsed_file(&result))
}

fn main() -> io::Result<()> {
    let worker = std::env::var_os("SUPERBEAN_WORKER");
    #[cfg(not(feature = "python"))]
    if worker.is_some() {
        return Err(io::Error::other(
            "SUPERBEAN_WORKER requires the python feature",
        ));
    }
    #[cfg(feature = "python")]
    let paths: Vec<PathBuf> = std::env::var_os("SUPERBEAN_PLUGIN_PATH")
        .map(|paths| std::env::split_paths(&paths).collect())
        .unwrap_or_default();
    let mut output = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        #[cfg(not(feature = "python"))]
        let runner = None;
        #[cfg(feature = "python")]
        let runner = worker.as_ref().map(|path| {
            superbean_python::Runner::new(
                PathBuf::from(path),
                paths.clone(),
                std::time::Duration::from_secs(5),
            )
            // baseline.py seeds random before each load.
            .with_seed(1)
        });
        #[cfg(feature = "python")]
        let runner = runner
            .as_ref()
            .map(|value| value as &dyn superbean_engine::PluginRunner);
        let result = serde_json::from_str(&line?)
            .map_err(|e| e.to_string())
            .and_then(|request| respond(request, runner))
            .unwrap_or_else(|error| json!({"error": error}));
        serde_json::to_writer(&mut output, &result)?;
        writeln!(output)?;
        output.flush()?;
    }
    Ok(())
}
