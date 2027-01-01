use beancore_api::*;
#[test]
fn k1_load_edit() {
    let s = "2000-01-01 open Assets:A\n";
    let l = load_text(s).unwrap();
    assert_eq!(l.directives(0, 1).unwrap().len(), 1);
    assert!(l.errors(0, 1).is_empty());
    let e = edit(s, 0, Change::Delete).unwrap();
    // FMT-2 keeps the newline outside the span.
    assert_eq!(e.apply(s).unwrap(), "\n");
    assert_eq!(
        edit(s, 0, Change::Replace("2000-01-01 open Assets:B".into()))
            .unwrap()
            .apply(s)
            .unwrap(),
        s.replace("Assets:A", "Assets:B")
    );
    assert_eq!(
        edit(s, 1, Change::Insert("2000-01-01 open Assets:B".into()))
            .unwrap()
            .apply(s)
            .unwrap(),
        format!("{s}2000-01-01 open Assets:B\n")
    );
    assert!(e.apply("changed").is_err());
}
#[test]
fn k1_pages_dates_context() {
    let t = "2024-01-01 open Assets:A\n2024-01-01 open Equity:B\n2024-01-02 * \"one\"\n  Assets:A  10.00 USD\n  Equity:B\n2024-01-02 * \"two\"\n  Assets:A  3 USD\n  Equity:B\n2024-01-03 price USD 1.25 CAD\n";
    let s = load_text(t).unwrap();
    assert!(s.errors(0, 5).is_empty());
    let d = s.directives(2, 1).unwrap().remove(0);
    assert!(d.date == "2024-01-02");
    assert!(s.context(&d.filename, 4).unwrap().contains("10.00"));
    assert!(!s.context(&d.filename, 4).unwrap().contains("13.00"));
    assert!(
        s.accounts(Some("2024-01-01"), true, 0, 1).unwrap()[0]
            .lots
            .is_empty()
    );
    assert!(
        s.accounts(None, true, 0, 1).unwrap()[0].lots[0]
            .units
            .number
            == "13.00"
    );
    assert_eq!(s.prices(0, 1)[0].rate, "1.25");
    assert!(!s.options().title.is_empty());
    assert!(s.print().unwrap().contains("one"));
    assert_eq!(
        s.query("select today() limit 1", "2024-03-01", false)
            .unwrap()
            .rows[0][0],
        Cell::Date {
            value: "2024-03-01".into()
        }
    );
}
#[test]
fn k1_resume() {
    let mut l = Load::new(Request::new("/x", ["/"]));
    let Step::File(id, _) = l.step().unwrap() else {
        panic!()
    };
    l.file(id, Ok(Vec::new().into())).unwrap();
    assert!(matches!(l.step(), Ok(Step::Done(_))));
    let mut l = Load::new(Request::new("/x", ["/"]));
    l.cancel();
    assert!(matches!(l.step(), Err(Error::Load(Failure::Cancelled))));
}

#[test]
fn pipe_4_required_validation_overrides_raw_and_never_calls_python() {
    struct UnexpectedWorker;
    impl PluginRunner for UnexpectedWorker {
        fn for_load(&self) -> Option<Box<dyn PluginRunner + '_>> {
            panic!("validation must not create a Python worker")
        }
        fn send(&self, _: Message) -> Result<(), String> {
            panic!("validation must not send a Python request")
        }
        fn poll(&self, _: std::time::Duration) -> Result<Option<Message>, String> {
            panic!("validation must not poll a Python worker")
        }
    }

    let text = concat!(
        "option \"plugin_processing_mode\" \"raw\"\n",
        "plugin \"test_python_plugin\"\n",
        "plugin \"beancount.plugins.auto_accounts\"\n",
        "2000-01-01 open Assets:A\n",
        "2000-01-02 * \"test\"\n  Assets:A  1 USD\n  Equity:Opening\n",
        "2000-01-03 balance Assets:A 3 USD\n",
    );
    let request = || Request::new("/ledger/main.bean", ["/ledger"]);
    let files = Memory([("/ledger/main.bean".into(), text.as_bytes().to_vec())].into());
    let raw = load_ledger(request(), &files, None).unwrap();
    assert_eq!(raw.options().plugin_processing_mode, ProcessingMode::Raw);
    assert!(
        !raw.errors(0, 10)
            .iter()
            .any(|d| d.error_class == "BalanceError")
    );

    let mut validated = request().with_required_validation();
    validated.prestart_python = true;
    let snapshot = load_ledger(validated, &files, Some(&UnexpectedWorker)).unwrap();
    assert_eq!(
        snapshot.options().plugin_processing_mode,
        ProcessingMode::Default
    );
    let errors = snapshot.errors(0, 10);
    assert_eq!(errors.len(), 2);
    assert!(
        errors
            .iter()
            .any(|d| d.message == "Python plugin unsupported: test_python_plugin")
    );
    assert!(
        errors
            .iter()
            .any(|d| d.error_class == "BalanceError" && d.line == 8)
    );
    assert!(
        snapshot.directives(0, 10).unwrap().iter().any(|d| {
            matches!(&d.kind, Kind::Open { account, .. } if account == "Equity:Opening")
        })
    );

    let mut load = Load::new(request().with_required_validation());
    let Step::File(id, _) = load.step().unwrap() else {
        panic!("expected the entry file")
    };
    load.file(id, Ok(text.as_bytes().to_vec().into())).unwrap();
    assert!(matches!(load.step().unwrap(), Step::Done(_)));
}
#[cfg(unix)]
#[test]
fn k1_disk() {
    use std::{fs, os::unix::fs::symlink};
    let d = std::env::temp_dir().join(format!("bc-disk-{}", std::process::id()));
    let root = d.join("root");
    fs::create_dir_all(&root).unwrap();
    fs::write(d.join("secret"), "x").unwrap();
    let link = root.join("link");
    symlink(d.join("secret"), &link).unwrap();
    let disk = Disk::new(vec![root.clone()]).unwrap();
    assert!(disk.read(link.to_str().unwrap()).is_err());
    assert!(disk.exists(link.to_str().unwrap()).is_err());
    assert!(disk.list(root.to_str().unwrap()).is_err());
    let p = root.join("é.bean");
    fs::write(&p, "2000-01-01 open Assets:A\n").unwrap();
    let req = disk.request(&p).unwrap();
    assert!(
        load_ledger(req, &disk, None)
            .unwrap()
            .errors(0, 1)
            .is_empty()
    );
    #[cfg(target_os = "macos")]
    assert!(disk.request(&root.join("e\u{301}.bean")).is_ok());
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn bql_19_print_rejects_absent_custom_arguments_only_in_selected_rows() {
    let ledger = load_text(include_str!("../../../tests/ledgers/bql/BQL-19-good.bean")).unwrap();
    assert!(
        matches!(ledger.query("print", "2020-01-01", false), Err(Error::Query(reason)) if reason.starts_with("TypeError"))
    );
    assert!(
        ledger
            .query("print from type != 'custom'", "2020-01-01", false)
            .is_ok()
    );
}

#[test]
fn file_1_shared_source_contract() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/ledgers/pipeline")
        .canonicalize()
        .unwrap();
    let disk = Disk::new(vec![root.clone()]).unwrap();
    let files = Memory(
        [(
            root.join("FILE-1-good.bean").to_string_lossy().into_owned(),
            vec![],
        )]
        .into(),
    );
    for source in [&files as &dyn FileSource, &disk] {
        assert!(source.exists(root.to_str().unwrap()).unwrap());
        assert!(
            source
                .exists(root.join("FILE-1-good.bean").to_str().unwrap())
                .unwrap()
        );
        assert!(
            !source
                .exists(root.join("FILE-1").to_str().unwrap())
                .unwrap()
        );
    }
}
#[test]
fn doctor_1_missing_opens_skips_closed_accounts_and_keeps_first_use_order() {
    // Expected text: bean-doctor missing-open 3.2.3.
    let text = include_str!("../../../tests/ledgers/doctor/DOCTOR-1-bad.bean");
    let good = include_str!("../../../tests/ledgers/doctor/DOCTOR-1-good.bean");
    assert_eq!(load_text(good).unwrap().missing_opens(), "");
    assert_eq!(
        load_text(text).unwrap().missing_opens(),
        "2026-01-05 open Assets:X\n2026-01-05 open Assets:Z\n2026-01-05 open Equity:Q\n\
         2026-01-05 open Assets:B\n2026-01-05 open Assets:Y\n\
         2026-01-09 open Assets:P\n2026-01-09 open Equity:P\n"
    );
}
#[test]
fn doctor_1_missing_opens_includes_incomplete_postings() {
    // Expected text: bean-doctor missing-open 3.2.3 for PIPE-11-bad.
    let text = include_str!("../../../tests/ledgers/pipeline/price-hole.inc");
    assert_eq!(
        load_text(text).unwrap().missing_opens(),
        "2000-01-01 open Assets:A\n2000-01-01 open Equity:E\n2000-01-01 open Assets:B\n"
    );
}

#[test]
fn plug_2_auto_accounts_leaves_no_missing_opens_for_incomplete_postings() {
    let text = concat!(
        "plugin \"beancount.plugins.auto_accounts\"\n",
        include_str!("../../../tests/ledgers/pipeline/price-hole.inc")
    );
    assert_eq!(load_text(text).unwrap().missing_opens(), "");
}
