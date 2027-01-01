use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn dir_1_stream_flushes_and_recovers_after_unsupported_modes() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_superbean-conformance"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/ledgers/syntax/DIR-1-good.bean")
        .canonicalize()
        .unwrap();
    for mode in ["invalid", "book", "load", "parse"] {
        writeln!(input, "{}", json!({"mode":mode,"queries":[],"file":file})).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let result: Value = serde_json::from_str(&line).unwrap();
        if mode != "invalid" {
            assert_eq!(result["directives"][0]["booking"], "FIFO");
        } else {
            assert_eq!(result, json!({"error":format!("unsupported mode: {mode}")}));
        }
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}
