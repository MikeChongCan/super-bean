use superbean_types::*;
fn amount(n: &str) -> Amount {
    Amount {
        number: n.parse().unwrap(),
        currency: "USD".into(),
    }
}
#[test]
fn d1_defaults_and_precision() {
    fn share<T: Send + Sync>() {}
    share::<ParsedDirective>();
    share::<Directive>();
    share::<Options>();
    share::<Diagnostic>();
    let mut o = Options::default();
    assert_eq!(o.title, "Beancount");
    assert_eq!(o.booking_method, Booking::Strict);
    assert_eq!(o.long_string_maxlines, 64);
    assert_eq!(o.tolerance_multiplier.to_string(), "0.5");
    assert_eq!(o.plugin_processing_mode, ProcessingMode::Default);
    assert_eq!(o.account_previous_earnings, "Earnings:Previous");
    for n in ["1.00", "-32.01", "1.000"] {
        o.dcontext.observe(&amount(n));
    }
    let p = &o.dcontext.currencies[&Currency::from("USD")];
    assert_eq!(
        (p.common(), p.maximum(), p.integer_max, p.has_sign),
        (Some(2), Some(3), 2, true)
    );
}
#[test]
fn d3_lots() {
    let mut i = Inventory::default();
    let cost = Cost {
        number: "2".parse().unwrap(),
        currency: "CAD".into(),
        date: Some(Date::new(2020, 2, 29).unwrap()),
        label: None,
    };
    for (n, old, k) in [
        ("0", None, MatchResult::Ignored),
        ("2", None, MatchResult::Created),
        ("0.00", Some("2"), MatchResult::Augmented),
        ("-4", Some("2.00"), MatchResult::Reduced),
        ("-0", Some("-2.00"), MatchResult::Reduced),
        ("2", Some("-2.00"), MatchResult::Reduced),
    ] {
        let (prev, kind) = i.add_amount(amount(n), None).unwrap();
        assert_eq!(kind, k);
        assert_eq!(
            prev.map(|p| p.units.number.to_string()),
            old.map(String::from)
        );
    }
    assert_eq!(i.iter().count(), 0);
    i.add_amount(amount("1"), Some(cost.clone())).unwrap();
    i.add_amount(amount("2"), None).unwrap();
    i.add_amount(
        amount("3"),
        Some(Cost {
            number: "2.00".parse().unwrap(),
            ..cost
        }),
    )
    .unwrap();
    assert_eq!(
        i.iter()
            .map(|p| p.units.number.to_string())
            .collect::<Vec<_>>(),
        ["4", "2"]
    );
}
#[test]
fn d4_meta_1_meta_3_duplicate_keys() {
    for site in [
        MetaSite::Directive,
        MetaSite::Transaction,
        MetaSite::Posting,
    ] {
        let mut m = Metadata::default();
        m.insert(site, "key", Value::Bool(true)).unwrap();
        m.insert(site, "second", Value::Null).unwrap();
        assert_eq!(
            m.insert(site, "key", Value::Bool(false)).is_err(),
            site != MetaSite::Directive
        );
        assert_eq!(
            m.iter().next(),
            Some(("key", &Value::Bool(site != MetaSite::Directive)))
        );
    }
    let mut v = Value::Tuple(vec![Value::List(vec![Value::Opaque {
        handle: 42,
        text: "repr".into(),
    }])]);
    v.freeze();
    assert_eq!(
        v,
        Value::Tuple(vec![Value::List(vec![Value::String("repr".into())])])
    );
}
#[test]
fn d4_sort_1_sort_2_date_rank_line() {
    let a = Account::from("Assets:A");
    let kinds: Vec<Entry<Posting>> = vec![
        Entry::Close { account: a.clone() },
        Entry::Document {
            account: a.clone(),
            filename: "x".into(),
            tags: Default::default(),
            links: Default::default(),
        },
        Entry::Commodity {
            currency: "USD".into(),
        },
        Entry::Pad {
            account: a.clone(),
            source_account: a.clone(),
        },
        Entry::Balance {
            account: a.clone(),
            amount: amount("1"),
            tolerance: None,
            diff_amount: None,
        },
        Entry::Open {
            account: a,
            currencies: None,
            booking: None,
        },
    ];
    let mut entries: Vec<Directive> = kinds
        .into_iter()
        .enumerate()
        .map(|(i, entry)| Directive {
            date: Date::new(2025, 1, 1).unwrap(),
            source: Source::plugin("<x>", i as i64),
            span: None,
            meta: Metadata::default(),
            entry,
        })
        .collect();
    let mut earlier_close = entries[0].clone();
    earlier_close.date = Date::new(2024, 12, 31).unwrap();
    earlier_close.source.line = 100;
    entries.push(earlier_close);
    entries.swap(2, 3);
    entries.sort_by_key(Directive::sort_key);
    assert_eq!(
        entries.iter().map(|e| e.source.line).collect::<Vec<_>>(),
        [100, 5, 4, 2, 3, 1, 0]
    );
}
#[test]
fn d5_identity() {
    let a = Account::from("資産:銀行:Épargne");
    assert_eq!(a.parent().unwrap().as_str(), "資産:銀行");
    assert_eq!(a.root(), "資産");
    assert_eq!(a.components().count(), 3);
    assert!(Account::from("Assets").parent().is_none());
    for (y, m, d) in [
        (1900, 2, 29),
        (0, 1, 1),
        (10000, 1, 1),
        (1, 0, 1),
        (1, 12, 32),
        (1, 1, 0),
    ] {
        assert!(Date::new(y, m, d).is_err())
    }
    assert_eq!(Date::new(1, 1, 1).unwrap().to_string(), "0001-01-01");
    assert_eq!(Date::new(9999, 12, 31).unwrap().to_string(), "9999-12-31");
    assert_eq!(Source::plugin("not/a/path\n", -1).line, -1);
    assert_eq!(ErrorCode::DuplicateMetadata.id(), "duplicate-metadata");
}
#[test]
fn d1_signed_line_limit_and_legacy_multiplier() {
    let o = Options {
        long_string_maxlines: -2,
        tolerance_multiplier: "0.25".parse().unwrap(),
        ..Options::default()
    };
    assert_eq!(o.long_string_maxlines, -2);
    assert_eq!(o.inferred_tolerance_multiplier.to_string(), "0.5");
}

#[test]
fn diagnostic_class_is_the_baseline_class_unless_a_plugin_names_its_own() {
    let mut d = Diagnostic {
        code: ErrorCode::Syntax,
        plugin_class: None,
        severity: Severity::Error,
        source: Source::file("a.bean", 1),
        message: String::new(),
        entry: None,
    };
    assert_eq!(d.class(), "ParserSyntaxError");
    d.code = ErrorCode::PluginCheck;
    d.plugin_class = Some("UnusedAccountError".into());
    assert_eq!(d.class(), "UnusedAccountError");
}
