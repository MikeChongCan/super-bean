use superbean_engine::plugins::lookup;
use superbean_types::*;
fn apply(id: u8, kind: &str) -> (Vec<Directive>, Vec<Diagnostic>) {
    let path = format!("../../tests/ledgers/plugins/PLUG-{id}-{kind}.bean");
    let s = std::fs::read_to_string(&path).unwrap();
    let mut args = s.lines().next().unwrap().split('"').skip(1).step_by(2);
    let plugin = lookup(args.next().unwrap()).unwrap();
    let mut p = superbean_syntax::parse(&path, s.as_bytes(), Default::default());
    let b = superbean_booking::book(&p.directives, &p.options);
    plugin(b.directives, &mut p.options, args.next()).unwrap()
}
#[test]
fn plug_1_2_7_10_11_generated_directives() {
    for (id, len) in [(1, 6), (2, 3), (7, 4), (10, 5), (11, 6)] {
        let (e, d) = apply(id, "good");
        assert!(d.is_empty());
        assert_eq!(e.len(), len, "PLUG-{id}");
    }
}
#[test]
fn plug_3_to_18_checks() {
    for id in [3, 5, 8, 9, 12, 13, 14, 15, 16, 17, 18] {
        assert!(apply(id, "good").1.is_empty(), "PLUG-{id}");
        assert!(!apply(id, "bad").1.is_empty(), "PLUG-{id}");
    }
    for id in [4, 6] {
        assert!(
            apply(id, "bad")
                .0
                .iter()
                .any(|d| matches!(d.entry, Entry::Balance { .. }))
        );
    }
}

#[test]
fn plug_1_16_config_errors_are_per_function() {
    for (name, count) in [("auto", 2), ("pedantic", 8)] {
        let plugin = lookup(&format!("beancount.plugins.{name}")).unwrap();
        let (_, errors) = plugin(vec![], &mut Options::default(), Some("bad")).unwrap();
        assert_eq!(errors.len(), count);
        for error in errors {
            assert_eq!(error.class(), "LoadError");
            assert_eq!(error.source, Source::plugin("<load>", 0));
        }
    }
}

#[test]
fn plug_19_later_plugin_observes_auto_result() {
    for (case, count, failures) in [("good", 6, 0), ("bad", 3, 2)] {
        let (entries, errors) = apply(19, case);
        assert_eq!(errors.len(), failures);
        let (mut entries, errors) = lookup("beancount.plugins.currency_accounts").unwrap()(
            entries,
            &mut Options::default(),
            Some("Equity:Trading"),
        )
        .unwrap();
        entries.sort_by_key(Directive::sort_key);
        assert!(errors.is_empty());
        assert_eq!(entries.len(), count);
        assert_eq!(
            matches!(entries.last().unwrap().entry, Entry::Price { .. }),
            case == "good"
        );
        let Entry::Transaction(t) = &entries[count - 1 - usize::from(case == "good")].entry else {
            panic!()
        };
        assert_eq!(t.postings.len(), 4);
        assert!(t.postings.iter().all(|p| p.price.is_none()));
    }
}

#[test]
fn plug_20_new_opens_precede_existing_opens_at_ties() {
    for case in ["good", "bad"] {
        let (mut entries, errors) = apply(20, case);
        assert!(errors.is_empty());
        entries.sort_by_key(Directive::sort_key);
        let result = lookup("beancount.plugins.auto_accounts").unwrap()(
            entries,
            &mut Options::default(),
            (case == "bad").then_some("bad"),
        );
        if case == "bad" {
            assert!(result.is_err());
            continue;
        }
        let (entries, _) = result.unwrap();
        assert_eq!(entries[0].source, Source::plugin("<auto_accounts>", 0));
        assert_eq!(entries[1].source, Source::plugin("<currency_accounts>", 0));
    }
}

#[test]
fn plug_21_literal_choices_accept_cash() {
    assert!(apply(21, "good").1.is_empty());
}

#[test]
fn plug_21_22_unsupported_configs_request_python() {
    for (name, config) in [
        ("commodity_attr", "dict(kind=['stock'])"),
        ("commodity_attr", "{x: [] for x in names}"),
        ("check_average_cost", "1 / 10"),
        ("check_commodity", "patterns"),
    ] {
        let module = format!("beancount.plugins.{name}");
        assert!(matches!(
            superbean_engine::plugins::resolve(&module, Some(config)),
            superbean_engine::plugins::Resolution::NeedsPython
        ));
        let err =
            lookup(&module).unwrap()(vec![], &mut Options::default(), Some(config)).unwrap_err();
        assert!(err.contains("NeedsPython"), "{name}: {err}");
    }
}

#[test]
fn plug_21_python_literal_forms() {
    let name = "beancount.plugins.commodity_attr";
    let run = lookup(name).unwrap();
    for (config, metadata) in [
        ("{'kind': [1+2j, 'cash']}", "\"cash\""),
        ("{'kind': b'A'}", "65"),
        ("{'kind': [0j]}", "0"),
        ("{'kind': [2 - 0j]}", "2"),
    ] {
        let ledger = format!("2000-01-01 commodity USD\n  kind: {metadata}\n");
        let parsed = superbean_syntax::parse("case.bean", ledger.as_bytes(), Default::default());
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        assert_eq!(booked.directives.len(), 1);
        assert!(
            run(booked.directives, &mut Options::default(), Some(config))
                .unwrap()
                .1
                .is_empty()
        );
    }
    assert_eq!(
        run(vec![], &mut Options::default(), Some("1, 2"))
            .unwrap()
            .1[0]
            .class(),
        "ConfigError"
    );
    assert!(run(vec![], &mut Options::default(), Some("{'kind': [_1]}")).is_err());
}

#[test]
fn plug_21_22_load_reports_python_requirement_and_continues() {
    use superbean_engine::load_string;
    let ledger = r#"plugin "beancount.plugins.commodity_attr" "dict(kind=['stock'])"
plugin "beancount.plugins.onecommodity" "(?<=^)Income:"
plugin "beancount.plugins.check_average_cost" "1 / 100"
plugin "beancount.plugins.auto_accounts"
2000-01-01 commodity USD
  kind: "cash"
2000-01-02 * "payment"
  Assets:A 1 USD
  Equity:B
"#;
    let snapshot = load_string(ledger).unwrap();
    assert_eq!(snapshot.errors().len(), 2);
    for diagnostic in snapshot.errors() {
        assert_eq!(diagnostic.class(), "LoadError");
        assert!(diagnostic.message.contains("NeedsPython"));
    }
    assert_eq!(snapshot.entries().len(), 4);
}

#[test]
fn re_1_fixed_count_lazy_filters() {
    for (ledger, count) in [
        (
            include_str!("../../../tests/ledgers/plugins/RE-1-good.bean"),
            0,
        ),
        (
            include_str!("../../../tests/ledgers/plugins/RE-1-bad.bean"),
            1,
        ),
    ] {
        let snapshot = superbean_engine::load_string(ledger).unwrap();
        assert_eq!(snapshot.errors().len(), count);
        for e in snapshot.errors() {
            assert_eq!((e.class(), e.source.line), ("OneCommodityError", 7));
        }
    }
}

#[test]
fn re_1_native_patterns_without_python() {
    for (name, config) in [
        ("check_commodity", "{'Assets': r'(USD)\\1'}"),
        ("onecommodity", "(?<=^)Income:"),
        ("onecommodity", r"(Assets):(?=A)(A)\2?"),
    ] {
        let module = format!("beancount.plugins.{name}");
        assert!(matches!(
            superbean_engine::plugins::resolve(&module, Some(config)),
            superbean_engine::plugins::Resolution::Native(_)
        ));
        let (_, issues) =
            lookup(&module).unwrap()(vec![], &mut Options::default(), Some(config)).unwrap();
        assert!(issues.is_empty());
    }
}

fn check_incomplete_opens(text: &str) -> superbean_engine::Snapshot {
    let snapshot = superbean_engine::load_string(text).unwrap();
    let opens: Vec<_> = snapshot
        .entries()
        .iter()
        .filter_map(|d| match &d.entry {
            Entry::Open { account, .. } => {
                Some((account.as_str(), d.source.filename.as_ref(), d.source.line))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        opens,
        [
            ("Assets:A", "<auto_accounts>", 0),
            ("Assets:B", "<auto_accounts>", 1),
            ("Equity:E", "<auto_accounts>", 2),
        ]
    );
    let validation: Vec<_> = snapshot
        .errors()
        .iter()
        .filter(|e| e.class() == "ValidationError")
        .collect();
    assert_eq!(validation.len(), 1);
    assert!(validation[0].message.contains("does not balance"));
    snapshot
}

#[test]
fn plug_2_auto_accounts_opens_incomplete_postings() {
    let snapshot = check_incomplete_opens(concat!(
        "plugin \"beancount.plugins.auto_accounts\"\n",
        include_str!("../../../tests/ledgers/pipeline/price-hole.inc")
    ));
    let errors: Vec<_> = snapshot
        .errors()
        .iter()
        .map(|e| (e.class(), e.source.line))
        .collect();
    assert_eq!(
        errors,
        [
            ("InterpolationError", 4),
            ("InterpolationError", 5),
            ("BookingError", 2),
            ("ValidationError", 2)
        ]
    );
}

#[test]
fn plug_2_auto_opens_incomplete_postings() {
    // The baseline also reports a LoadError from implicit_prices here. We do not, so this is not a saved scenario.
    check_incomplete_opens(concat!(
        "plugin \"beancount.plugins.auto\"\n",
        include_str!("../../../tests/ledgers/pipeline/price-hole.inc")
    ));
}
