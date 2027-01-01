use super::*;

#[test]
fn bql_12_repr_escapes_non_printable_unicode_and_str_omits_empty_cost_label() {
    assert_eq!(
        string(&V::Str("a\u{200b}é'".into()), true),
        "\"a\\u200bé'\""
    );
    let p = Position {
        units: Amount {
            number: "1".parse().unwrap(),
            currency: "SHARE".into(),
        },
        cost: Some(Cost {
            number: "1.0".parse().unwrap(),
            currency: "USD".into(),
            date: Some(Date::new(2000, 1, 1).unwrap()),
            label: Some(String::new()),
        }),
    };
    assert_eq!(
        string(&V::Position(p), false),
        "1 SHARE {1.0 USD, 2000-01-01}"
    );
}

#[test]
fn bql_12_text_narrows_headers_and_csv_keeps_decimal_alignment() {
    let columns = [
        ("long_number", "Decimal"),
        ("flag", "str"),
        ("none", "NoneType"),
    ]
    .into_iter()
    .map(|(name, datatype)| Column {
        name: name.into(),
        datatype: datatype.into(),
    })
    .collect();
    let out = Output {
        columns,
        rows: vec![
            vec![V::Dec("1.0".parse().unwrap()), V::Str("*".into()), V::Null],
            vec![
                V::Dec("-2.15".parse().unwrap()),
                V::Str("!".into()),
                V::Null,
            ],
        ],
    };
    let context = DisplayContext::default();
    assert_eq!(
        out.text(&context),
        "long_  f  n\n-----  -  -\n 1.0   *   \n-2.15  !   \n"
    );
    assert_eq!(
        out.csv(&context),
        "long_number,flag,none\r\n 1.0 ,*,\r\n-2.15,!,\r\n"
    );
}

#[test]
fn bql_12_positions_render_at_ledger_precision() {
    let columns = [Column {
        name: "position".into(),
        datatype: "Position".into(),
    }]
    .to_vec();
    let mut context = DisplayContext::default();
    let usd: Currency = "USD".into();
    let xyz: Currency = "XYZ".into();
    let money = |number: &str, currency: &Currency| Amount {
        number: number.parse().unwrap(),
        currency: currency.clone(),
    };
    context.observe(&money("2.52", &usd));
    context.observe(&money("1.0", &xyz));
    context.commas = true;
    let out = Output {
        columns,
        rows: vec![
            vec![V::Position(Position {
                units: money("2", &xyz),
                cost: Some(Cost {
                    number: "1.23".parse().unwrap(),
                    currency: usd.clone(),
                    date: Some(Date::new(2000, 1, 2).unwrap()),
                    label: Some("lot".into()),
                }),
            })],
            vec![V::Position(Position {
                units: money("-1234", &usd),
                cost: None,
            })],
        ],
    };
    assert_eq!(
        out.csv(&context),
        "position\r\n    2.0  XYZ { 1.23 USD}\r\n-1234.00 USD            \r\n"
    );
}

#[test]
fn bql_12_print_keeps_written_precision_and_aligns_accounts() {
    let parsed = superbean_syntax::parse(
        "<string>",
        b"2000-01-01 open Assets:A USD\n2000-01-01 open Equity:B\n2000-01-02 * \"text\"\n  Assets:A 1.00 USD\n  Equity:B -1.00 USD\n",
        Default::default(),
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let booked = superbean_booking::book(&parsed.directives, &parsed.options);
    assert!(booked.diagnostics.is_empty(), "{:?}", booked.diagnostics);
    let columns = tables::schema("print").unwrap();
    let output = Output {
        columns,
        rows: tables::rows("print", &booked.directives)
            .map(|row| vec![row.get("ROW(*)").unwrap()])
            .collect(),
    };
    let expected = "2000-01-01 open Assets:A                                        USD\n2000-01-01 open Equity:B\n\n2000-01-02 * \"text\"\n  Assets:A   1.00 USD\n  Equity:B  -1.00 USD\n";
    assert_eq!(output.text(&DisplayContext::default()), expected);
    assert_eq!(output.csv(&DisplayContext::default()), expected);
    let identifiers: Vec<_> = tables::rows("entries", &booked.directives)
        .map(|row| row.get("id").unwrap())
        .collect();
    assert_eq!(
        identifiers,
        [
            V::Str("d3a303da1fb866c311338da1ebbba9ff".into()),
            V::Str("1bf789dc821ca74f46f08fffd3606e97".into()),
            V::Str("b85e487f86a7cab601e66013432f4ebe".into()),
        ]
    );
}

#[test]
fn bql_19_custom_without_values_has_none_in_its_repr() {
    let parsed = superbean_syntax::parse(
        "<string>",
        b"2020-01-01 custom \"budget\"\n",
        Default::default(),
    );
    let booked = superbean_booking::book(&parsed.directives, &parsed.options);
    let output = execute(
        "print",
        &booked.directives,
        &parsed.options,
        booked.directives[0].date,
    )
    .unwrap();
    assert_eq!(
        string(&output.rows[0][0], true),
        "Custom(meta={'filename': '<string>', 'lineno': 1}, date=datetime.date(2020, 1, 1), type='budget', values=None)"
    );
}
