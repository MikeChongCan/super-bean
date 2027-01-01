use superbean_engine::*;
use superbean_types::*;
#[test]
fn inc_1_wrong_answers_missing_and_cancel() {
    let mut l = Load::new(Request::new("/main", ["/"]));
    let Step::NeedFile { id, .. } = l.step() else {
        panic!()
    };
    assert!(l.resume_file(id + 1, Err("no".into())).is_err());
    assert!(l.resume_directory(id, Ok(vec![])).is_err());
    l.resume_file(id, Err("no".into())).unwrap();
    let Step::Done(s) = l.step() else { panic!() };
    assert_eq!(s.errors()[0].class(), "LoadError");
    let mut l = Load::new(Request::new("/main", ["/"]));
    l.cancel();
    assert!(matches!(l.step(), Step::Failed(Failure::Cancelled)));
}
#[test]
fn pipe_7_commit_then_failure_then_continue() {
    let mut l = Load::new(Request::new("/main", ["/"]));
    let Step::NeedFile { id, .. } = l.step() else {
        panic!()
    };
    l.resume_file(id,Ok(b"plugin \"a\" \"\"\nplugin \"b\"\nplugin \"c\"\n2000-01-01 open Assets:A\n2000-01-02 open Assets:B\n".to_vec().into())).unwrap();
    for i in 0..3 {
        let Step::NeedPlugin { mut message } = l.step() else {
            panic!()
        };
        let superbean_plugin::Body::Run(r) = message.body else {
            panic!()
        };
        assert_eq!(r.config.as_deref(), (i == 0).then_some(""));
        let mut s = r.state;
        assert!(s.entries[0].date < s.entries[1].date);
        if i > 0 {
            assert_eq!(s.options.title, "new");
        }
        s.entries.reverse();
        s.options.title = "new".into();
        message.body = if i == 1 {
            superbean_plugin::Body::Failure {
                message: "failed".into(),
                traceback: String::new(),
            }
        } else {
            superbean_plugin::Body::Success(Box::new(s))
        };
        l.resume_plugin(message).unwrap();
    }
    let Step::Done(s) = l.step() else { panic!() };
    assert_eq!(s.errors().len(), 1);
    assert_eq!(s.errors()[0].code, ErrorCode::Plugin);
}
#[test]
fn ops_1_2_3_ledger_operations() {
    let a = load_string(include_str!(
        "../../../tests/ledgers/pipeline/OPS-1-good.bean"
    ))
    .unwrap();
    assert_eq!(ops::filter_tag("t", a.entries()).count(), 1);
    assert_eq!(ops::group_entries_by_link(a.entries())["l"].len(), 2);
    let z = ops::compress(a.entries(), |_| true).unwrap();
    let t = z
        .iter()
        .find_map(|d| match &d.entry {
            Entry::Transaction(t) => Some(t),
            _ => None,
        })
        .unwrap();
    assert!(t.postings[0].units.number.is_zero());
    let b = load_string(include_str!(
        "../../../tests/ledgers/pipeline/OPS-2-good.bean"
    ))
    .unwrap();
    assert_eq!(
        ops::get_commodity_lifetimes(b.entries()).unwrap()[&("ABC".into(), Some("USD".into()))][0]
            .1,
        Some(Date::new(2000, 1, 3).unwrap())
    );
    let c = load_string(include_str!(
        "../../../tests/ledgers/pipeline/OPS-3-good.bean"
    ))
    .unwrap();
    assert_eq!(
        ops::find_balance_currencies(c.entries(), None)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn inc_7_multiple_roots_runtime_options_and_limits() {
    let mut memory = Memory::default();
    memory.0.insert("/one/sub/m".into(),b"include \"../accounts\"\ninclude \"/two/**/*.inc\"\ninclude \"/one-away/x\"\noption \"operating_currency\" \"USD\"\n".to_vec());
    memory.0.insert(
        "/one/accounts".into(),
        b"2000-01-01 open Assets:A\n".to_vec(),
    );
    memory.0.insert(
        "/two/x/a.inc".into(),
        b"option \"operating_currency\" \"CAD\"\n2000-01-01 price ABC 2.00 CAD\n".to_vec(),
    );
    memory.0.insert("/two/.x/b.inc".into(), b"invalid".to_vec());
    let req = || Request::new("/one/sub/m", ["/one", "/two"]);
    let s = load(req(), &memory, None).unwrap();
    assert_eq!(s.entries().len(), 2);
    assert_eq!(s.errors().len(), 1);
    assert!(s.errors()[0].message.contains("Unauthorized"));
    assert_eq!(
        s.options().include,
        ["/one/accounts", "/one/sub/m", "/two/x/a.inc"]
    );
    assert_eq!(
        s.options().operating_currency,
        [Currency::from("USD"), Currency::from("CAD")]
    );
    assert_eq!(
        s.options().dcontext.currencies[&Currency::from("CAD")].maximum(),
        Some(2)
    );
    assert!(s.options().commodities.is_empty());
    assert_eq!(s.prices().forward_pairs().len(), 1);
    assert!(s.realization().unwrap().get(&"Assets:A".into()).is_some());
    fn send_sync<T: Send + Sync>(_: &T) {}
    send_sync(&s);
    assert!(std::ptr::eq(s.entries(), s.clone().entries()));
    let mut r = req();
    r.max_files = 1;
    assert!(matches!(load(r, &memory, None), Err(Failure::Limit)));
    let mut r = req();
    r.max_bytes = 2;
    assert!(matches!(load(r, &memory, None), Err(Failure::Limit)));
    let mut r = req();
    r.max_directories = 0;
    assert!(matches!(load(r, &memory, None), Err(Failure::Limit)));
}
#[test]
fn opt_5_input_hash_and_invalid_encoding() {
    let bytes = b"2000-01-01 event \"a\" \"\xff\"\n2000-01-02 open Assets:A\n";
    let s = load(
        Request::new("/main", ["/"]),
        &Memory([("/main".into(), bytes.to_vec())].into()),
        None,
    )
    .unwrap();
    assert_eq!(s.errors()[0].code, ErrorCode::Lexer);
    assert_eq!(s.errors()[0].source.line, 1);
    assert_eq!(s.entries().len(), 1);
    assert_eq!(
        load_string("").unwrap().options().input_hash,
        "d41d8cd98f00b204e9800998ecf8427e"
    );
}
#[test]
fn pipe_1_2_5_documents_then_plugin_then_pad() {
    use superbean_plugin::Body;
    let mut l = Load::new(Request::new("/main", ["/"]));
    let Step::NeedFile { id, .. } = l.step() else {
        panic!()
    };
    l.resume_file(id,Ok(b"option \"documents\" \"docs\"\nplugin \"probe\"\n2000-01-01 open Assets:A\n2000-01-01 open Equity:E\n2000-01-02 pad Assets:A Equity:E\n2000-01-03 balance Assets:A 1 USD\n".to_vec().into())).unwrap();
    for (name, directory) in [("Assets", true), ("A", true), ("2000-01-01-proof", false)] {
        let Step::NeedDirectory { id, .. } = l.step() else {
            panic!()
        };
        assert_eq!(
            l.resume_directory(
                id,
                Ok(vec![Child {
                    name: "..".into(),
                    directory: true
                }])
            ),
            Err(Failure::WrongAnswer)
        );
        l.resume_directory(
            id,
            Ok(vec![Child {
                name: name.into(),
                directory,
            }]),
        )
        .unwrap();
    }
    let Step::NeedPlugin { mut message } = l.step() else {
        panic!()
    };
    let mut wrong = message.clone();
    wrong.call += 1;
    assert_eq!(l.resume_plugin(wrong), Err(Failure::WrongAnswer));
    let Body::Run(r) = message.body else { panic!() };
    assert!(r.config.is_none());
    assert!(
        r.state
            .entries
            .iter()
            .any(|d| matches!(d.entry, Entry::Document { .. }))
    );
    assert!(
        !r.state
            .entries
            .iter()
            .any(|d| matches!(d.entry, Entry::Transaction(_)))
    );
    message.body = Body::Success(Box::new(r.state));
    l.resume_plugin(message).unwrap();
    let Step::Done(s) = l.step() else { panic!() };
    assert!(s.errors().is_empty());
    assert!(
        s.entries()
            .iter()
            .any(|d| matches!(&d.entry,Entry::Transaction(t) if t.flag=='P'))
    );
    assert_eq!(
        load_string("plugin \"probe\"").unwrap().errors()[0].code,
        ErrorCode::PluginUnavailable
    );
}

#[test]
fn val_10_worker_reads_are_authorized_and_handles_freeze() {
    use superbean_plugin::{Body, Message};
    let mut l = Load::new(Request::new("/book/main", ["/book"]));
    let Step::NeedFile { id, .. } = l.step() else {
        panic!()
    };
    l.resume_file(
        id,
        Ok(b"plugin \"worker\"\n2000-01-01 open Assets:A\n"
            .to_vec()
            .into()),
    )
    .unwrap();
    let Step::NeedPlugin { message } = l.step() else {
        panic!()
    };
    let Body::Run(r) = message.body else { panic!() };
    let reply = |body| Message {
        load: message.load,
        call: message.call,
        body,
    };
    l.resume_plugin(reply(Body::Read("../other".into())))
        .unwrap();
    assert!(matches!(
        l.step(),
        Step::NeedPlugin {
            message: Message {
                body: Body::FileError(_),
                ..
            }
        }
    ));
    l.resume_plugin(reply(Body::Read("child".into()))).unwrap();
    let Step::NeedFile { id, path } = l.step() else {
        panic!()
    };
    assert_eq!(path, "/book/child");
    l.resume_file(id, Ok(vec![42].into())).unwrap();
    let Step::NeedPlugin { message } = l.step() else {
        panic!()
    };
    assert_eq!(message.body, Body::Contents(vec![42]));
    let mut state = r.state;
    let mut d = state.entries[0].clone();
    d.meta
        .insert(
            MetaSite::Directive,
            "handle",
            Value::Opaque {
                handle: 9,
                text: "frozen".into(),
            },
        )
        .unwrap();
    d.entry = Entry::Document {
        account: "Assets:A".into(),
        filename: "relative".into(),
        tags: Default::default(),
        links: Default::default(),
    };
    state.entries.push(d);
    l.resume_plugin(reply(Body::Success(Box::new(state))))
        .unwrap();
    let Step::Done(s) = l.step() else { panic!() };
    assert_eq!(s.errors().len(), 1);
    assert_eq!(s.errors()[0].code, ErrorCode::Validation);
    assert_eq!(
        s.entries()[1].meta.iter().next().unwrap().1,
        &Value::String("frozen".into())
    );
}

#[test]
fn ops_2_weekend_lifetimes_and_open_end() {
    use ops::*;
    let d = |n| Date::new(2000, 1, n).unwrap();
    let friday = Date::new(1999, 12, 31).unwrap();
    let key = (Currency::from("ABC"), Some(Currency::from("USD")));
    let ranges = vec![(d(1), Some(d(3))), (d(5), None)];
    let map = Lifetimes::from([(key.clone(), ranges.clone())]);
    assert_eq!(compress_intervals_days(&ranges, 2), ranges);
    assert_eq!(compress_lifetimes_days(&map, 3)[&key], [(d(1), None)]);
    assert_eq!(
        trim_intervals(&ranges, Some(d(3)), Some(d(6))),
        [(d(3), Some(d(3))), (d(5), Some(d(6)))]
    );
    let dates = |v: Vec<Required>| v.into_iter().map(|p| p.0).collect::<Vec<_>>();
    assert_eq!(
        dates(required_weekly_prices(&map, d(10))),
        [friday, friday, d(7)]
    );
    assert_eq!(
        dates(required_daily_prices(&map, d(10), true)),
        [friday, d(5), d(6), d(7)]
    );
    assert_eq!(required_daily_prices(&map, d(10), false).len(), 7);
}
#[test]
fn ops_3_price_cutoff_excludes_endpoint() {
    use ops::*;
    let s = load_string(include_str!(
        "../../../tests/ledgers/pipeline/OPS-3-good.bean"
    ))
    .unwrap();
    let e = s.entries();
    assert!(find_currencies_priced(e, Some(Date::new(2000, 1, 2).unwrap())).is_empty());
    assert_eq!(find_currencies_converted(e, None).len(), 1);
    assert_eq!(
        find_unpriced_currencies(e, None).unwrap(),
        [Currency::from("CAD")].into()
    );
    let s = load_string(include_str!(
        "../../../tests/ledgers/pipeline/OPS-2-good.bean"
    ))
    .unwrap();
    assert_eq!(find_currencies_at_cost(s.entries(), None).len(), 1);
    assert!(
        find_balance_currencies(s.entries(), None)
            .unwrap()
            .is_empty()
    );
    let s = load_string(include_str!(
        "../../../tests/ledgers/pipeline/OPS-1-good.bean"
    ))
    .unwrap();
    assert_eq!(filter_link("l", s.entries()).count(), 2);
    let transactions: Vec<_> = filter_link("l", s.entries()).cloned().collect();
    assert_eq!(get_common_accounts(&transactions).len(), 2);
}
#[test]
fn pipe_7_cancel_during_booking_and_worker_poll() {
    let p = superbean_syntax::parse(
        "m",
        b"2000-01-01 open Assets:A\n2000-01-02 open Assets:B\n",
        Default::default(),
    );
    let mut count = 0;
    let token = Cancel::default();
    let result = superbean_booking::book_with_check(&p.directives, &p.options, || {
        count += 1;
        if count == 2 {
            token.cancel()
        }
        token.check()
    });
    assert!(matches!(result, Err(Failure::Cancelled)));
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Waiting(Cancel, AtomicBool);
    impl PluginRunner for Waiting {
        fn send(&self, msg: superbean_plugin::Message) -> Result<(), String> {
            if matches!(msg.body, superbean_plugin::Body::Cancel) {
                self.1.store(true, Ordering::Relaxed);
            }
            Ok(())
        }
        fn poll(
            &self,
            _: std::time::Duration,
        ) -> Result<Option<superbean_plugin::Message>, String> {
            self.0.cancel();
            Ok(None)
        }
    }
    let request = Request::new("/m", ["/"]);
    let runner = Waiting(request.cancel.clone(), AtomicBool::new(false));
    let files = Memory([("/m".to_string(), b"plugin \"test\"\n".to_vec())].into());
    assert!(matches!(
        load(request, &files, Some(&runner)),
        Err(Failure::Cancelled)
    ));
    assert!(runner.1.load(Ordering::Relaxed));
}
#[test]
fn opt_5_metadata_hash_matches_file_stat_encoding() {
    let mut l = Load::new(Request::new("/main", ["/"]));
    let Step::NeedFile { id, .. } = l.step() else {
        panic!()
    };
    l.resume_file(
        id,
        Ok(FileData {
            bytes: vec![],
            modified_ns: 1_730_000_000_123_456_789,
        }),
    )
    .unwrap();
    let Step::Done(s) = l.step() else { panic!() };
    assert_eq!(s.options().input_hash, "0488a584ce3429b7f3f65a58e72a7efb");
}

#[test]
fn ops_4_cost_does_not_price_plain_units() {
    for (ledger, unpriced) in [
        (
            include_str!("../../../tests/ledgers/pipeline/OPS-4-good.bean"),
            false,
        ),
        (
            include_str!("../../../tests/ledgers/pipeline/OPS-4-bad.bean"),
            true,
        ),
    ] {
        let s = load_string(ledger).unwrap();
        assert_eq!(
            ops::find_unpriced_currencies(s.entries(), None)
                .unwrap()
                .contains(&Currency::from("ABC")),
            unpriced
        );
    }
}

#[test]
fn doc_2_checks_that_a_document_exists_without_reading_it() {
    struct Files(Memory);
    impl FileSource for Files {
        fn read(&self, path: &str) -> Result<FileData, String> {
            assert_eq!(path, "/main", "a document must not be read");
            self.0.read(path)
        }
        fn list(&self, path: &str) -> Result<Vec<Child>, String> {
            self.0.list(path)
        }
        fn exists(&self, path: &str) -> Result<bool, String> {
            self.0.exists(path)
        }
    }
    let ledger = "2020-01-01 open Assets:A\n\
                  2020-01-02 document Assets:A \"yes.pdf\"\n\
                  2020-01-02 document Assets:A \"no.pdf\"\n";
    let files = Files(Memory(
        [
            ("/main".into(), ledger.as_bytes().to_vec()),
            ("/yes.pdf".into(), vec![]),
        ]
        .into(),
    ));
    let s = load(Request::new("/main", ["/"]), &files, None).unwrap();
    let errors: Vec<_> = s
        .errors()
        .iter()
        .map(|e| (e.class(), e.source.line))
        .collect();
    assert_eq!(errors, [("DocumentError", 3)]);
}

#[test]
fn safe_4_failed_subdirectory_with_matching_sibling() {
    let mut l = Load::new(Request::new("/main", ["/"]));
    loop {
        match l.step() {
            Step::NeedFile { id, path } => l
                .resume_file(
                    id,
                    Ok(if path == "/main" {
                        b"include \"*/*.bean\"\n".to_vec()
                    } else {
                        b"2000-01-01 open Assets:A\n".to_vec()
                    }
                    .into()),
                )
                .unwrap(),
            Step::NeedDirectory { id, path } => l
                .resume_directory(
                    id,
                    match path.as_str() {
                        "/" => Ok(["good", "bad"]
                            .map(|name| Child {
                                name: name.into(),
                                directory: true,
                            })
                            .to_vec()),
                        "/good" => Ok(vec![Child {
                            name: "a.bean".into(),
                            directory: false,
                        }]),
                        "/bad" => Err("denied".into()),
                        _ => panic!(),
                    },
                )
                .unwrap(),
            Step::Done(s) => {
                assert_eq!(s.entries().len(), 1);
                assert!(
                    s.errors()
                        .iter()
                        .any(|e| e.message.contains("/bad") && e.message.contains("denied"))
                );
                break;
            }
            _ => panic!(),
        }
    }
}

#[test]
fn inc_6_missing_glob_directory_reports_only_the_unmatched_pattern() {
    struct Missing;
    impl FileSource for Missing {
        fn read(&self, _: &str) -> Result<FileData, String> {
            Ok(b"include \"parts/*.bean\"\n".to_vec().into())
        }
        fn list(&self, _: &str) -> Result<Vec<Child>, String> {
            Err("directory not found".into())
        }
        fn exists(&self, path: &str) -> Result<bool, String> {
            Ok(path == "/main.bean")
        }
    }
    let s = load(Request::new("/main.bean", ["/"]), &Missing, None).unwrap();
    assert_eq!(s.errors().len(), 1);
    assert_eq!(
        s.errors()[0].message,
        "File glob \"parts/*.bean\" does not match any files"
    );
}

#[test]
fn file_1_memory_recognizes_directories() {
    let files = Memory([("/dir/main".into(), Vec::new())].into());
    for path in ["/", "/dir", "/dir/main"] {
        assert!(files.exists(path).unwrap(), "{path}");
    }
    assert!(!files.exists("/di").unwrap());
    assert!(Memory::default().exists("/").unwrap());
}

#[test]
fn file_2_scan_only_matching_account_segments() {
    for (account, limit, count) in [("BankAccount", 2, 1), ("Bank", 3, 2), ("Bank:Cash", 4, 2)] {
        let text = format!("option \"documents\" \"docs\"\n2000-01-01 open Assets:{account}\n");
        let files = Memory(
            [
                ("/main".into(), text.into_bytes()),
                ("/docs/Assets/Bank/2000-01-02.pdf".into(), vec![]),
                ("/docs/Assets/Bank/Cash/2000-01-03.pdf".into(), vec![]),
            ]
            .into(),
        );
        let mut request = Request::new("/main", ["/"]);
        request.max_directories = limit;
        let s = load(request, &files, None).unwrap();
        assert_eq!(s.entries().len(), count);
        assert!(s.errors().is_empty());
    }
}

#[test]
fn tol_8_preserve_inference_order_and_hide_wildcard() {
    let s = load_string(include_str!(
        "../../../tests/ledgers/plugins/TOL-8-good.bean"
    ))
    .unwrap();
    let d = s.entries().last().unwrap();
    let (_, Value::Dict(values)) = d.meta.iter().find(|(k, _)| *k == "__tolerances__").unwrap()
    else {
        panic!()
    };
    assert_eq!(
        values.iter().map(|(key, _)| key).collect::<Vec<_>>(),
        ["ZAR", "USD"]
    );
}

#[test]
fn tol_8_default_keys_keep_option_order() {
    let s=load_string("option \"inferred_tolerance_default\" \"ZAR:0.01\"\noption \"inferred_tolerance_default\" \"EUR:0.01\"\n2000-01-01 open Assets:A\n2000-01-02 * \"swap\"\n  Assets:A 1 EUR\n  Assets:A -1 EUR\n  Assets:A 1 ZAR\n  Assets:A -1 ZAR\n").unwrap();
    let d = s.entries().last().unwrap();
    let (_, Value::Dict(values)) = d.meta.iter().find(|(k, _)| *k == "__tolerances__").unwrap()
    else {
        panic!()
    };
    assert_eq!(
        values.iter().map(|(key, _)| key).collect::<Vec<_>>(),
        ["ZAR", "EUR"]
    );
}
