use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use superbean_conformance::{Canonical, validate_accounts};
use superbean_syntax::{Limits, parse};

fn files(root: &Path, extension: &str) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for entry in root.read_dir().unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            result.extend(files(&path, extension));
        } else if path.extension().is_some_and(|ext| ext == extension) {
            result.push(path);
        }
    }
    result.sort_unstable();
    result
}

fn compared(mut result: Value) -> Value {
    let errors = result["errors"].as_array_mut().expect("diagnostic array");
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
        error.as_object_mut().unwrap().remove("message");
    }
    result
}

#[test]
fn parse_matches_every_baseline_fixture() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests")
        .canonicalize()
        .unwrap();
    let ledger_root = tests.join("ledgers");
    let expected_root = tests.join("expected");
    let ledgers = files(&ledger_root, "bean");
    let expected_files = files(&expected_root, "json");
    assert!(!ledgers.is_empty(), "no ledgers found");
    assert_eq!(
        ledgers
            .iter()
            .map(|ledger| {
                expected_root
                    .join(ledger.strip_prefix(&ledger_root).unwrap())
                    .with_extension("json")
            })
            .collect::<Vec<_>>(),
        expected_files,
        "snapshot paths must match fixture paths",
    );
    let mut failures = Vec::new();
    for (ledger, expected) in ledgers.iter().zip(expected_files) {
        let snapshot: Value = serde_json::from_slice(&std::fs::read(&expected).unwrap()).unwrap();
        assert!(
            snapshot["parse"].is_object(),
            "missing parse snapshot in {}",
            expected.display()
        );
        let actual = compared(parse_fixture(ledger));
        let expected = compared(snapshot["parse"].clone());
        if actual != expected {
            let path = ledger.strip_prefix(&ledger_root).unwrap().display();
            let details = if std::env::var_os("SUPERBEAN_FIXTURE_DIFF").is_some() {
                format!("\nexpected: {expected}\nactual:   {actual}")
            } else {
                String::new()
            };
            failures.push(format!("{path}{details}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} parse fixtures differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn parse_fixture(ledger: &Path) -> Value {
    let mut parsed = parse(
        ledger.to_str().unwrap(),
        &std::fs::read(ledger).unwrap(),
        Limits::default(),
    );
    validate_accounts(&mut parsed);
    Canonical::new(ledger).parsed_file(&parsed)
}

#[test]
fn lex_5_invalid_line_preserves_adjacent_directives() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests")
        .canonicalize()
        .unwrap();
    let ledger = tests.join("ledgers/syntax/LEX-5-bad.bean");
    let expected = tests.join("expected/syntax/LEX-5-bad.json");
    let expected: Value = serde_json::from_slice(&std::fs::read(expected).unwrap()).unwrap();
    let actual = parse_fixture(&ledger);
    for key in ["file", "line", "class"] {
        assert_eq!(
            actual["errors"][0][key],
            expected["parse"]["errors"][0][key]
        );
    }
    assert_eq!(actual["directives"], expected["parse"]["directives"]);
}

#[test]
fn dir_10_absolute_document_paths_are_relative_to_the_entry_directory() {
    let file = Path::new("/books/ledger/main.bean");
    let parsed = parse(
        "/books/ledger/main.bean",
        b"2000-01-01 document Assets:A \"/books/proof.pdf\"\n",
        Limits::default(),
    );
    assert_eq!(
        Canonical::new(file).parsed_file(&parsed)["directives"][0]["filename"],
        "../proof.pdf"
    );
}

fn unavailable_builtins(relative: &Path) -> &[&str] {
    if relative.parent() != Some(Path::new("python")) {
        return &[];
    }
    match relative.file_stem().and_then(|stem| stem.to_str()) {
        Some("PY-5-good" | "PY-5-bad") => &[
            "check_average_cost",
            "check_commodity",
            "commodity_attr",
            "commodity_attr",
        ],
        Some("PY-6-good" | "PY-6-bad") => &["check_average_cost"],
        _ => &[],
    }
}

#[test]
fn pipe_1_to_12_book_and_load_ledgers() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests")
        .canonicalize()
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_superbean-conformance"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut failures = vec![];
    let has_worker = cfg!(feature = "python") && std::env::var_os("SUPERBEAN_WORKER").is_some();
    for ledger in files(&root.join("ledgers"), "bean") {
        let relative = ledger.strip_prefix(root.join("ledgers")).unwrap();
        let expected: Value = serde_json::from_slice(
            &std::fs::read(root.join("expected").join(relative).with_extension("json")).unwrap(),
        )
        .unwrap();
        let parsed = parse(
            ledger.to_str().unwrap(),
            &std::fs::read(&ledger).unwrap(),
            Limits::default(),
        );
        for mode in ["book", "load"] {
            if mode == "load"
                && !has_worker
                && parsed.options.plugin.iter().any(|(m, _)| {
                    !m.starts_with("beancount.plugins.") && !m.starts_with("beancount.ops.")
                })
            {
                continue;
            }
            writeln!(input, "{}", json!({"file":ledger,"mode":mode,"queries":[]})).unwrap();
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            let actual: Value = serde_json::from_str(&line).unwrap();
            let mut reference = expected[mode].clone();
            // This request compares the ledger without executing queries.
            reference["queries"] = json!([]);
            let unavailable = unavailable_builtins(relative);
            if mode == "load" && !has_worker && !unavailable.is_empty() {
                let mut errors = Value::Array(
                    unavailable
                        .iter()
                        .map(|module| {
                            json!({
                                "class": "LoadError",
                                "file": "<load>",
                                "line": "0",
                                "message": format!(
                                    "NeedsPython: beancount.plugins.{module} configuration requires a Python runner"
                                ),
                            })
                        })
                        .collect(),
                );
                if relative.file_stem().is_some_and(|s| s == "PY-5-bad") {
                    let one = reference["errors"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|e| e["class"] == "OneCommodityError")
                        .unwrap();
                    errors.as_array_mut().unwrap().push(one.clone());
                }
                assert_eq!(actual["errors"], errors, "{}", relative.display());
                reference["errors"] = errors;
            }
            let actual = compared(actual);
            let reference = compared(reference);
            if actual != reference {
                let details = if std::env::var_os("SUPERBEAN_FIXTURE_DIFF").is_some() {
                    format!("\nexpected: {reference}\nactual:   {actual}")
                } else {
                    String::new()
                };
                failures.push(format!("{mode} {}{details}", relative.display()));
            }
        }
    }
    drop(input);
    assert!(child.wait().unwrap().success());
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn tol_7_exact_cap_preserves_scale() {
    for (case, tolerance) in [("good", "0.50000"), ("bad", "0.5")] {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../tests/ledgers/booking/TOL-7-{case}.bean"));
        let parsed = parse(
            file.to_str().unwrap(),
            &std::fs::read(&file).unwrap(),
            Limits::default(),
        );
        let superbean_types::Entry::Transaction(tx) = &parsed.directives[2].entry else {
            panic!()
        };
        let inferred = superbean_booking::infer_tolerances(&tx.postings, &parsed.options).unwrap();
        assert_eq!(
            inferred[&superbean_types::Currency::from("CAD")].to_string(),
            tolerance
        );
    }
}
