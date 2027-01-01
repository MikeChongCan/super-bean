#![no_main]

use superbean_types::{Amount, Cost, Date, Directive, Entry, Options, Posting, Source, Transaction};
use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;

fn ledger(date: Date) -> Vec<Directive> {
    let source = |line| Source::file("fuzz.bean", line);
    let first = "Assets:Shares";
    let second = "Equity:Opening";
    let open = |name: &str, line| Directive {
        source: source(line),
        span: None,
        meta: Default::default(),
        date,
        entry: Entry::Open {
            account: name.into(),
            currencies: None,
            booking: None,
        },
    };
    let amount = |number: &str, currency: &str| Amount {
        number: number.parse().expect("decimal"),
        currency: currency.into(),
    };
    let posting = |name: &str, units, cost, price, line| Posting {
        account: name.into(),
        units,
        cost,
        price,
        flag: None,
        meta: Some(Default::default()),
        source: Some(source(line)),
        span: None,
    };
    vec![
        open(first, 1),
        open(second, 2),
        Directive {
            source: source(3),
            span: None,
            meta: Default::default(),
            date,
            entry: Entry::Price {
                currency: "ABC".into(),
                amount: amount("1.50", "USD"),
            },
        },
        Directive {
            source: source(4),
            span: None,
            meta: Default::default(),
            date,
            entry: Entry::Transaction(Transaction {
                flag: '*',
                payee: None,
                narration: "Opening balance".into(),
                tags: ["opening".into()].into(),
                links: Default::default(),
                postings: vec![
                    posting(
                        first,
                        amount("2", "ABC"),
                        Some(Cost {
                            number: amount("1.25", "USD").number,
                            currency: "USD".into(),
                            date: Some(date),
                            label: Some("first".into()),
                        }),
                        Some(amount("1.50", "USD")),
                        5,
                    ),
                    posting(second, amount("-2.50", "USD"), None, None, 6),
                ],
            }),
        },
    ]
}

fuzz_target!(|bytes: &[u8]| {
    static SNAPSHOT: OnceLock<(Vec<Directive>, Options, Date)> = OnceLock::new();
    let (entries, options, today) = SNAPSHOT.get_or_init(|| {
        let today = Date::new(2000, 2, 29).expect("date");
        (ledger(today), Options::default(), today)
    });
    let sql = String::from_utf8_lossy(bytes);
    if let Ok(output) = superbean_query::execute(&sql, entries, options, *today) {
        assert!(
            output
                .rows
                .iter()
                .all(|row| row.len() == output.columns.len())
        );
    }
});
