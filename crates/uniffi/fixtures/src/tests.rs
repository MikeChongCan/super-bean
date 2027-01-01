use crate::fixtures::{compared, fixture_files};
use serde_json::json;
use std::path::Path;

#[test]
fn all_ledgers_including_external_have_a_baseline() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests");
    let files = fixture_files(&root).unwrap();
    assert!(files.len() > 300);
    assert_eq!(
        files.iter().filter(|f| f.starts_with("external")).count(),
        10
    );
}

#[test]
fn fixture_comparison_keeps_diagnostic_location_and_multiplicity() {
    let mut expected = json!({"errors": [
        {"class": "BalanceError", "file": "main.bean", "line": "4", "message": "expected"}
    ]});
    let mut actual = expected.clone();
    actual["errors"][0]["message"] = json!("actual");
    assert_eq!(compared(actual.clone()), compared(expected.clone()));
    actual["errors"][0]["line"] = json!("5");
    assert_ne!(compared(actual), compared(expected.clone()));
    let error = expected["errors"][0].clone();
    let single = expected.clone();
    expected["errors"].as_array_mut().unwrap().push(error);
    assert_ne!(compared(expected), compared(single));
}

#[test]
fn missing_ledger_and_extra_baseline_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    std::fs::create_dir(path.join("ledgers")).unwrap();
    std::fs::create_dir(path.join("expected")).unwrap();
    std::fs::write(path.join("ledgers/main.bean"), "").unwrap();
    std::fs::write(path.join("expected/main.json"), "{}").unwrap();
    assert_eq!(fixture_files(path).unwrap().len(), 1);

    std::fs::write(path.join("expected/extra.json"), "{}").unwrap();
    assert!(fixture_files(path).unwrap_err().contains("extra.json"));
    std::fs::remove_file(path.join("expected/extra.json")).unwrap();
    std::fs::write(path.join("ledgers/other.bean"), "").unwrap();
    std::fs::write(path.join("expected/other.json"), "{}").unwrap();
    std::fs::remove_file(path.join("ledgers/main.bean")).unwrap();
    assert!(
        fixture_files(path)
            .unwrap_err()
            .contains("extra [\"main.json\"]")
    );
    std::fs::remove_file(path.join("ledgers/other.bean")).unwrap();
    assert!(
        fixture_files(path)
            .unwrap_err()
            .contains("No ledger fixtures")
    );
}

#[test]
fn missing_baseline_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    std::fs::create_dir(path.join("ledgers")).unwrap();
    std::fs::create_dir(path.join("expected")).unwrap();
    std::fs::write(path.join("ledgers/main.bean"), "").unwrap();
    assert!(
        fixture_files(path)
            .unwrap_err()
            .contains("missing [\"main.json\"]")
    );
}

#[test]
fn changed_directive_reports_its_json_pointer() {
    let expected = json!({"errors":[],"directives":[{"account":"Assets:A"}]});
    let actual = json!({"errors":[],"directives":[{"account":"Assets:B"}]});
    assert_ne!(compared(actual.clone()), compared(expected.clone()));

    let difference = crate::fixtures::first_difference(&expected, &actual);
    assert_eq!(difference.pointer, "/directives/0/account");
    assert_eq!(difference.expected.as_deref(), Some("\"Assets:A\""));
    assert_eq!(difference.actual.as_deref(), Some("\"Assets:B\""));
}
