use std::{fs, process::Command};
const GOOD: &str = "2000-01-01 open Assets:A\n2000-01-01 open Equity:B\n2000-01-02 * \"x\"\n  Assets:A 1 USD\n  Equity:B\n";
#[test]
fn k7_baseline() {
    let d = std::env::temp_dir().join(format!("bc-cli-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("ok"), GOOD).unwrap();
    fs::write(d.join("bad"), "bad\n").unwrap();
    let run = |args: &str, status: i32| {
        let o = Command::new(env!("CARGO_BIN_EXE_superbean"))
            .current_dir(&d)
            .args(args.split_whitespace())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(status), "{args} {:?}", o);
        String::from_utf8(o.stdout).unwrap()
    };
    assert_eq!(run("check ok", 0), "");
    run("check bad", 1);
    run("check --cache-filename cache ok", 0);
    assert!(d.join("cache").is_file());
    run("check --cache-filename cache bad", 1);
    run("check -C --cache-filename disabled ok", 0);
    assert!(!d.join("disabled").exists());
    run("check absent", 1);
    run("check .", 1);
    run("format absent", 2);
    run("format .", 2);
    run("query ok bad", 1);
    run("query absent select account", 0);
    run("query . select account", 1);
    run("doctor lex absent", 2);
    run("doctor parse .", 1);
    assert!(run("doctor context ok 4", 0).contains("Balances before"));
    assert!(run("doctor lex ok", 0).contains("Assets:A"));
    assert!(run("doctor parse ok", 0).contains("Transaction"));
    assert_eq!(run("doctor missing-open ok", 0), "");
    fs::write(d.join("plugin"), "plugin \"sample_plugin\"\n").unwrap();
    #[cfg(not(feature = "python"))]
    run("check plugin", 1);
    let json: serde_json::Value = serde_json::from_str(&run("check --json bad", 1)).unwrap();
    assert_eq!(json["errors"][0]["lineno"], 1);
    assert_eq!(run("format ok", 0), GOOD.replace("A 1", "A  1"));
    assert_eq!(
        run("query ok select account, units(position) as u", 0),
        "account     u   \n--------  ------\nAssets:A   1 USD\nEquity:B  -1 USD\n"
    );
    assert_eq!(
        run("query -f csv ok select account, units(position) as u", 0),
        "account,u\r\nAssets:A, 1 USD\r\nEquity:B,-1 USD\r\n"
    );
    fs::write(d.join("decimal"), GOOD.replace("1 USD", "2500.00 USD")).unwrap();
    assert_eq!(
        run("query -m decimal select units(position) as u", 0),
        "u (USD) \n--------\n 2500.00\n-2500.00\n"
    );
    fs::write(d.join("crlf"), GOOD.trim_end().replace('\n', "\r\n")).unwrap();
    run("format -i crlf", 0);
    assert_eq!(
        fs::read_to_string(d.join("crlf")).unwrap(),
        GOOD.replace("A 1", "A  1")
    );
    let ex = run("example", 0);
    assert_eq!(ex, run("example", 0));
    fs::write(d.join("sample"), ex).unwrap();
    run("check sample", 0);
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(
            Command::new(env!("CARGO_BIN_EXE_superbean"))
                .arg("check")
                .arg(std::ffi::OsStr::from_bytes(b"x\xff"))
                .output()
                .unwrap()
                .status
                .code(),
            Some(1)
        );
    }
    fs::remove_dir_all(d).unwrap();
}

fn invoke(dir: &std::path::Path, args: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_superbean"))
        .current_dir(dir)
        .args(args.split_whitespace())
        .output()
        .unwrap()
}
#[test]
fn safe_5_roots() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    fs::create_dir(p.join("book")).unwrap();
    fs::create_dir(p.join("shared")).unwrap();
    fs::write(p.join("shared/data"), GOOD).unwrap();
    fs::write(p.join("book/main"), "include \"../shared/data\"\n").unwrap();
    for cmd in [
        "check book/main",
        "check --root book --root shared book/main",
    ] {
        assert!(invoke(p, cmd).status.success(), "{cmd}");
    }
    for cmd in [
        "check --root book book/main",
        "--root shared check book/main",
        "--root book doctor parse shared/data",
        "--root book format shared/data",
    ] {
        assert_eq!(invoke(p, cmd).status.code(), Some(1), "{cmd}");
    }
}
#[cfg(unix)]
#[test]
fn safe_4_links_and_documents() {
    use std::os::unix::fs::symlink;
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    fs::create_dir_all(p.join("docs/Assets/A")).unwrap();
    fs::create_dir(p.join("parts")).unwrap();
    fs::write(p.join("parts/ok.bean"), GOOD).unwrap();
    symlink("gone", p.join("parts/bad.bean")).unwrap();
    symlink("gone", p.join("docs/Assets/A/2020-01-01 missing")).unwrap();
    fs::write(p.join("docs/Assets/A/2020-01-02 present"), "").unwrap();
    fs::write(
        p.join("main"),
        "include \"parts/*.bean\"\noption \"documents\" \"docs\"\n",
    )
    .unwrap();
    let o = invoke(p, "query main PRINT");
    let out = String::from_utf8(o.stdout).unwrap();
    let err = String::from_utf8(o.stderr).unwrap();
    assert!(
        out.contains("open Assets:A") && out.contains("missing") && out.contains("present"),
        "{out} {err}"
    );
    assert!(err.contains("bad.bean") && err.contains("missing"), "{err}");
    symlink("../../", p.join("parts/outside")).unwrap();
    let o = invoke(p, "query --root . main PRINT");
    assert!(String::from_utf8_lossy(&o.stdout).contains("open Assets:A"));
    assert!(String::from_utf8_lossy(&o.stderr).contains("outside"));
}
#[test]
fn safe_8_atomic_query() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    fs::write(p.join("main"), "include \"child\"\n").unwrap();
    fs::write(p.join("child"), GOOD).unwrap();
    fs::hard_link(p.join("child"), p.join("alias")).unwrap();
    fs::write(p.join("out"), "old").unwrap();
    for (file, query) in [
        ("out", "bad"),
        ("main", "PRINT"),
        ("child", "PRINT"),
        ("alias", "PRINT"),
    ] {
        let before = fs::read(p.join(file)).unwrap();
        assert!(
            !invoke(p, &format!("query main -o {file} {query}"))
                .status
                .success()
        );
        assert_eq!(fs::read(p.join(file)).unwrap(), before);
    }
    assert!(invoke(p, "query main -o out PRINT").status.success());
    assert!(
        fs::read_to_string(p.join("out"))
            .unwrap()
            .contains("Assets:A")
    );
}
#[cfg(unix)]
#[test]
fn safe_10_closed_pipe() {
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_superbean"))
        .args(["example", "--end", "2200-01-01"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let o = child.wait_with_output().unwrap();
    assert_eq!(
        o.status.code(),
        Some(141),
        "{:?}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(o.stderr.is_empty());
}
#[test]
fn safe_11_aliases_follow_baseline() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    fs::write(p.join("É.bean"), "2000-01-01 open Assets:A\n").unwrap();
    fs::hard_link(p.join("É.bean"), p.join("alias")).unwrap();
    for alias in ["alias", "é.bean", "E\u{301}.bean"] {
        if !p.join(alias).exists() {
            continue;
        }
        fs::write(
            p.join("main"),
            format!("include \"É.bean\"\ninclude \"{alias}\"\n"),
        )
        .unwrap();
        let o = invoke(p, "check main");
        assert_eq!(o.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("Duplicate open"),
            "{alias}"
        );
    }
}

#[test]
fn safe_8_only_publish_a_successful_query_batch() {
    use std::{io::Write, process::Stdio};
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main"), GOOD).unwrap();
    for input in ["PRINT\nbad\n", "quit\n"] {
        let path = dir.path().join("out");
        fs::write(&path, "original").unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_superbean"))
            .current_dir(dir.path())
            .args(["query", "-o", "out", "main"])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.success(), input == "quit\n");
        assert_eq!(fs::read_to_string(path).unwrap(), "original");
    }
}

#[test]
fn safe_5_existing_format_target_is_also_read_under_roots() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("book")).unwrap();
    fs::write(p.join("book/main"), GOOD).unwrap();
    fs::write(p.join("out"), "outside").unwrap();
    assert!(
        !invoke(p, "--root book format book/main -o out")
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(p.join("out")).unwrap(), "outside");
}
