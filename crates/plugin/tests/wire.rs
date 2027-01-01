use superbean_plugin::*;
use superbean_types::*;
fn check(m: Message) {
    let bytes = encode(&m).unwrap();
    assert_eq!(decode(&bytes).unwrap(), m);
    assert_eq!(encode(&decode(&bytes).unwrap()).unwrap(), bytes);
    for n in 0..bytes.len() {
        assert!(decode(&bytes[..n]).is_err());
    }
    let mut bad = bytes.clone();
    bad.push(0);
    assert!(decode(&bad).is_err());
    let mut bad = bytes;
    bad[4] = 99;
    assert!(decode(&bad).is_err());
}
#[test]
fn i1_messages() {
    fn share<T: Send + Sync>() {}
    share::<Message>();
    share::<Box<dyn PluginRunner>>();
    let mut meta = Metadata::default();
    meta.insert(
        MetaSite::Directive,
        "x",
        Value::Tuple(vec![
            Value::Null,
            Value::Number("-0.00".parse().unwrap()),
            Value::Opaque {
                handle: u64::MAX,
                text: "object".into(),
            },
        ]),
    )
    .unwrap();
    let entry = Directive {
        date: Date::new(2000, 2, 29).unwrap(),
        source: Source::plugin("<worker>", -1),
        meta,
        span: None,
        entry: Entry::Commodity {
            currency: "EUR".into(),
        },
    };
    let state = PluginState {
        entries: vec![entry],
        options: Options::default(),
        diagnostics: vec![],
    };
    for body in [
        Body::Run(Box::new(Request {
            module: "a.b".into(),
            config: Some(String::new()),
            files: vec![File {
                path: "a/b.py".into(),
                data: vec![0, 255],
            }],
            state: state.clone(),
        })),
        Body::Success(Box::new(state)),
        Body::Read("a".into()),
        Body::List(".".into()),
        Body::Contents(vec![0, 255]),
        Body::Directory(vec!["a".into()]),
        Body::FileError("denied".into()),
        Body::Cancel,
        Body::Failure {
            message: "x".into(),
            traceback: "trace".into(),
        },
    ] {
        check(Message {
            load: 1,
            call: 2,
            body,
        });
    }
}
#[test]
fn i1_invalid() {
    for suffix in [
        &[0xdd, 255, 255, 255, 255][..],
        &[0x91; 10000],
        &[0xdf, 255, 255, 255, 255],
        &[0xdb, 255, 255, 255, 255],
    ] {
        let mut data = b"BCPL\x01".to_vec();
        data.extend(suffix);
        assert!(decode(&data).is_err());
    }
}
#[test]
fn i1_per_plugin_commit() {
    let mut state = PluginState {
        entries: vec![],
        options: Options::default(),
        diagnostics: vec![],
    };
    let mut next = state.clone();
    next.options.title = "A".into();
    let result = Message {
        load: 7,
        call: 1,
        body: Body::Success(Box::new(next)),
    };
    assert!(state.commit(7, 1, result).is_ok());
    for body in [
        Body::Failure {
            message: "failed".into(),
            traceback: "error".into(),
        },
        Body::Cancel,
        Body::Success(Box::new(PluginState {
            options: Options::default(),
            ..state.clone()
        })),
    ] {
        let call = if matches!(&body, Body::Success(_)) {
            1
        } else {
            2
        };
        assert!(
            state
                .commit(
                    7,
                    2,
                    Message {
                        load: 7,
                        call,
                        body
                    }
                )
                .is_err()
        );
        assert_eq!(state.options.title, "A");
    }
}
#[test]
fn i1_golden_cancel() {
    let m = Message {
        load: 1,
        call: 2,
        body: Body::Cancel,
    };
    assert_eq!(encode(&m).unwrap(), b"BCPL\x01\x93\x01\x02\xa6Cancel");
}

#[test]
fn pipe_3_sorted_commit_and_snapshot() {
    let date = Date::new(2020, 2, 29).unwrap();
    let source = Source::file("example.bean", 17);
    let span = Span { start: 0, end: 42 };
    let account = Account::from("Assets:Épargne");
    let currency = Currency::from("USD");
    let amount = Amount {
        number: "-0.00".parse().unwrap(),
        currency: currency.clone(),
    };
    let mut meta = Metadata::default();
    let handle = Value::Opaque {
        handle: 7,
        text: "visible".into(),
    };
    meta.insert(MetaSite::Transaction, "object", handle.clone())
        .unwrap();
    let values = vec![
        Value::Dict(meta.clone()),
        Value::String("x".into()),
        Value::Amount(amount.clone()),
        Value::Number("1e-1000027".parse().unwrap()),
        Value::Account(account.clone()),
        Value::Currency(currency.clone()),
        Value::Date(date),
        Value::Bool(false),
        Value::List(vec![Value::Tag("tag".into())]),
        handle,
    ];
    let cost = Cost {
        number: "0.01".parse().unwrap(),
        currency: currency.clone(),
        date: Some(date),
        label: Some("label".into()),
    };
    let posting = Posting {
        account: account.clone(),
        units: amount.clone(),
        cost: Some(cost.clone()),
        price: Some(amount.clone()),
        flag: Some('!'),
        meta: Some(meta.clone()),
        source: Some(source.clone()),
        span: Some(span),
    };
    let bodies = vec![
        Entry::Close {
            account: account.clone(),
        },
        Entry::Commodity {
            currency: currency.clone(),
        },
        Entry::Pad {
            account: account.clone(),
            source_account: "Equity:E".into(),
        },
        Entry::Transaction(Transaction {
            flag: '*',
            payee: Some("".into()),
            narration: "n".into(),
            tags: Default::default(),
            links: Default::default(),
            postings: vec![posting],
        }),
        Entry::Note {
            account: account.clone(),
            comment: "x".into(),
            tags: Default::default(),
            links: Default::default(),
        },
        Entry::Document {
            account: account.clone(),
            filename: "x".into(),
            tags: Default::default(),
            links: Default::default(),
        },
        Entry::Query {
            name: "q".into(),
            query_string: "select".into(),
        },
        Entry::Event {
            event_type: "x".into(),
            description: "".into(),
        },
        Entry::Price {
            currency: currency.clone(),
            amount: amount.clone(),
        },
        Entry::Balance {
            account: account.clone(),
            amount: amount.clone(),
            tolerance: Some("0.010".parse().unwrap()),
            diff_amount: None,
        },
        Entry::Custom {
            custom_type: "x".into(),
            values: values
                .into_iter()
                .map(|value| ValueType {
                    value,
                    dtype: "object".into(),
                })
                .collect(),
        },
        Entry::Open {
            account: account.clone(),
            currencies: Some(vec![currency.clone()]),
            booking: Some(Booking::StrictWithSize),
        },
    ];
    let entries: Vec<Directive> = bodies
        .into_iter()
        .map(|entry| Directive {
            source: source.clone(),
            span: Some(span),
            date,
            entry,
            meta: Metadata::default(),
        })
        .collect();
    let parsed = ParsedDirective {
        date,
        source: source.clone(),
        span,
        meta: meta.clone(),
        entry: Entry::Transaction(ParsedTransaction {
            flag: '!',
            payee: None,
            narration: "n".into(),
            tags: Default::default(),
            links: Default::default(),
            postings: vec![ParsedPosting {
                account,
                units: Field::Missing,
                cost: Some(CostSpec {
                    number_per: Field::Missing,
                    number_total: Some(Field::Known("5.00".parse().unwrap())),
                    currency: Field::Known(currency),
                    date: None,
                    label: None,
                    merge: false,
                }),
                price: Some(PriceSpec::Total(ParsedAmount {
                    number: Field::Missing,
                    currency: Field::Missing,
                })),
                flag: None,
                span,
                source: Some(source.clone()),
                meta: Some(meta),
            }],
        }),
    };
    let diagnostics = [
        RelatedEntry::Parsed(Box::new(parsed)),
        RelatedEntry::Booked(Box::new(entries[3].clone())),
    ]
    .into_iter()
    .map(|entry| Diagnostic {
        code: ErrorCode::DuplicateMetadata,
        plugin_class: Some("MyError".into()),
        severity: Severity::Error,
        entry: Some(entry),
        message: "bad".into(),
        source: source.clone(),
    })
    .collect();
    let mut state = PluginState {
        entries,
        diagnostics,
        options: Options::default(),
    };
    state.options.dcontext.observe(&amount);
    let response = Message {
        load: 3,
        call: 5,
        body: Body::Success(Box::new(state.clone())),
    };
    let bytes = encode(&response).unwrap();
    assert!(bytes.windows(5).any(|s| s == b"-0.00"));
    assert_eq!(decode(&bytes).unwrap(), response);
    assert_eq!(encode(&decode(&bytes).unwrap()).unwrap(), bytes);
    state.commit(3, 5, response).unwrap();
    assert_eq!(
        state
            .entries
            .iter()
            .map(|e| e.sort_key().1)
            .collect::<Vec<_>>(),
        [-2, -1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2]
    );
    assert!(matches!(state.entries[2].entry, Entry::Commodity { .. }));
    state.freeze();
    let frozen = encode(&Message {
        load: 3,
        call: 5,
        body: Body::Success(Box::new(state)),
    })
    .unwrap();
    assert!(!frozen.windows(6).any(|s| s == b"Opaque"));
    assert!(frozen.windows(7).any(|s| s == b"visible"));
    let mut inv = Inventory::default();
    let units = Amount {
        number: "1.000".parse().unwrap(),
        ..amount
    };
    inv.add_amount(
        units.clone(),
        Some(Cost {
            date: None,
            ..cost.clone()
        }),
    )
    .unwrap();
    inv.add_amount(units, Some(cost)).unwrap();
    assert_eq!(inv.iter().len(), 2);
    let data = rmp_serde::to_vec(&inv).unwrap();
    assert_eq!(rmp_serde::from_slice::<Inventory>(&data).unwrap(), inv);
}

#[test]
fn i1_noncanonical_and_limits() {
    let mut data = b"BCPL\x01\x93\xcc\x01\x02\xa6Cancel".to_vec();
    assert_eq!(decode(&data), Err(WireError::Malformed));
    data.resize(MAX_FRAME + 1, 0);
    assert_eq!(decode(&data), Err(WireError::Limit));
    let invalid_date = rmp_serde::to_vec(&(2021u16, 2u8, 29u8)).unwrap();
    assert!(rmp_serde::from_slice::<Date>(&invalid_date).is_err());
    let sample = encode(&Message {
        load: 7,
        call: 1,
        body: Body::Read("path".into()),
    })
    .unwrap();
    for i in 5..sample.len() {
        for byte in 0..=255 {
            let mut altered = sample.clone();
            altered[i] = byte;
            if let Ok(m) = decode(&altered) {
                assert_eq!(encode(&m).unwrap(), altered)
            }
        }
    }
}
