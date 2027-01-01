use superbean_api::*;
#[test]
fn fmt_2_booked_include_edit() {
    let input = "; é\r\n2025-01-02 close Assets:A\r\n2025-01-01 open Assets:A\r\n";
    let files = Memory(
        [
            ("/root".into(), b"include \"a\"\n".to_vec()),
            ("/a".into(), input.as_bytes().to_vec()),
        ]
        .into(),
    );
    let s = load_ledger(Request::new("/root", ["/"]), &files, None).unwrap();
    let d = s.directives(0, 1).unwrap().remove(0);
    assert_eq!(d.index, 0);
    assert!(matches!(d.kind, Kind::Open { .. }));
    let draft = Draft {
        date: d.date,
        metadata: vec![],
        kind: Kind::Commodity {
            currency: "USD".into(),
        },
    };
    let e = s
        .edit(
            0,
            Operation::Replace {
                draft: draft.clone(),
            },
        )
        .unwrap();
    assert_eq!(e.filename, "/a");
    assert_eq!(
        e.apply(input).unwrap(),
        input.replace("open Assets:A", "commodity USD")
    );
    assert!(matches!(e.apply("other"), Err(Error::Changed)));
    assert!(
        s.edit(0, Operation::Insert { draft })
            .unwrap()
            .apply(input)
            .unwrap()
            .contains("commodity USD\r\n2025")
    );
    assert_eq!(
        s.edit(1, Operation::Delete).unwrap().apply(input).unwrap(),
        input.replace("2025-01-02 close Assets:A", "")
    );
}
#[test]
fn fmt_2_typed_roundtrip() {
    let s = load_text(include_str!(
        "../../../tests/ledgers/format/FMT-2-good.bean"
    ))
    .unwrap();
    let mut kinds = std::collections::HashSet::new();
    for d in s.directives(0, 100).unwrap() {
        if d.generated {
            assert!(matches!(
                s.edit(d.index, Operation::Delete),
                Err(Error::Generated)
            ));
            continue;
        }
        kinds.insert(std::mem::discriminant(&d.kind));
        let draft = Draft {
            date: d.date,
            metadata: d.metadata,
            kind: d.kind,
        };
        let t = build(draft).unwrap();
        assert!(print_directive(&t, 0).is_ok(), "{t}");
    }
    assert_eq!(kinds.len(), 12);
}

#[test]
fn bal_1_diagnostic_links_to_final_balance() {
    let s = load_text(include_str!(
        "../../../tests/ledgers/pipeline/BAL-1-bad.bean"
    ))
    .unwrap();
    let d = s.errors(0, 1).remove(0);
    assert_eq!(d.code, "balance");
    assert_eq!(d.error_class, "BalanceError");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.directive_index, Some(2));
}
#[test]
fn pad_1_generated_transaction_is_not_editable() {
    let s = load_text(include_str!(
        "../../../tests/ledgers/pipeline/PAD-1-good.bean"
    ))
    .unwrap();
    let d = s
        .directives(0, 10)
        .unwrap()
        .into_iter()
        .find(|d| d.generated)
        .unwrap();
    assert!(d.range.is_none());
    assert!(matches!(
        s.edit(d.index, Operation::Delete),
        Err(Error::Generated)
    ));
}
#[test]
fn bql_3_composites_are_typed() {
    let s = load_text(include_str!("../../../tests/ledgers/bql/BQL-3-good.bean")).unwrap();
    let table = s
        .query(
            "select account, sum(position), count(*) group by account",
            "2025-01-01",
            false,
        )
        .unwrap();
    assert_eq!(table.rows.len(), 2);
    assert!(
        matches!(table.rows[0].as_slice(),[Cell::Text{..},Cell::Inventory{lots},Cell::Integer{value}] if lots.len()==1 && value=="1")
    );
    let table = s
        .query(
            "select meta, tags, position, date, number limit 1",
            "2025-01-01",
            false,
        )
        .unwrap();
    assert!(
        matches!(
            table.rows[0].as_slice(),
            [
                Cell::Dict { .. },
                Cell::Set { .. },
                Cell::Position { .. },
                Cell::Date { .. },
                Cell::Number { .. }
            ]
        ),
        "{:?}",
        table.rows
    );
}
#[test]
fn fmt_2_empty_append_and_invalid_draft() {
    let s = load_text("").unwrap();
    let mut draft = Draft {
        date: "2000-01-01".into(),
        metadata: vec![],
        kind: Kind::Commodity {
            currency: "USD".into(),
        },
    };
    assert_eq!(
        s.edit(
            0,
            Operation::Insert {
                draft: draft.clone()
            }
        )
        .unwrap()
        .apply("")
        .unwrap(),
        "2000-01-01 commodity USD\n"
    );
    draft.kind = Kind::Commodity {
        currency: "USD\n2000-01-01 commodity EUR".into(),
    };
    assert!(matches!(build(draft), Err(Error::Print)));
}

#[test]
fn book_12_snapshot_preserves_the_unresolved_price() {
    let bad = load_text(include_str!(
        "../../../tests/ledgers/booking/BOOK-12-bad.bean"
    ))
    .unwrap();
    assert!(bad.unresolved(0, 0).is_empty());
    assert!(bad.unresolved(1, 1).is_empty());
    let rows = bad.unresolved(0, 10);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.transaction_line, 6);
    assert_eq!(row.index, 0);
    assert!(row.booked);
    assert_eq!(row.posting.account, "Assets:Shares");
    assert_eq!(
        row.posting.amount.as_ref().unwrap().number.as_deref(),
        Some("-4")
    );
    let price = &row.posting.price.as_ref().unwrap().amount;
    assert_eq!(price.number, None);
    assert_eq!(price.currency.as_deref(), Some("AUD"));
    let good = load_text(include_str!(
        "../../../tests/ledgers/booking/BOOK-12-good.bean"
    ))
    .unwrap();
    assert!(good.unresolved(0, 10).is_empty());
}

#[test]
fn pipe_10_snapshot_preserves_an_unbooked_posting() {
    let files = Memory(
        [
            (
                "/main.bean".into(),
                include_bytes!("../../../tests/ledgers/pipeline/PIPE-10-bad.bean").to_vec(),
            ),
            (
                "/partial.inc".into(),
                include_bytes!("../../../tests/ledgers/pipeline/partial.inc").to_vec(),
            ),
        ]
        .into(),
    );
    let snapshot = load_ledger(Request::new("/main.bean", ["/"]), &files, None).unwrap();
    let rows = snapshot.unresolved(0, 10);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.transaction_filename, "/partial.inc");
    assert_eq!(row.transaction_line, 1);
    assert_eq!(row.index, 1);
    assert!(!row.booked);
    assert_eq!(row.posting.account, "Equity:E");
    let amount = row.posting.amount.as_ref().unwrap();
    assert_eq!(amount.number, None);
    assert_eq!(amount.currency.as_deref(), Some("ABC"));
    let cost = row.posting.cost.as_ref().unwrap();
    assert_eq!(cost.total, Some(TotalCost::Number { number: "5".into() }));
}
