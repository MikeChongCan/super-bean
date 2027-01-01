use std::time::{Duration, Instant};
use superbean_booking::book;
use superbean_types::*;

const SPAN: Span = Span { start: 0, end: 0 };
const LIVE_LOTS: usize = 3_000;

fn directive(date: Date, line: u32, entry: Entry<ParsedPosting>) -> ParsedDirective {
    ParsedDirective {
        source: Source::file("scale.bean", line),
        span: SPAN,
        meta: Metadata::default(),
        date,
        entry,
    }
}

fn posting(account: &str, units: Field<ParsedAmount>, cost: Option<CostSpec>) -> ParsedPosting {
    ParsedPosting {
        account: account.into(),
        units,
        cost,
        price: None,
        flag: None,
        meta: None,
        source: None,
        span: SPAN,
    }
}

fn ledger(count: usize, fifo_reductions: bool) -> Vec<ParsedDirective> {
    let opening = Date::new(1999, 1, 1).unwrap();
    let mut entries = Vec::with_capacity(count + 2);
    for (i, account) in ["Assets:Fund", "Assets:Cash"].into_iter().enumerate() {
        entries.push(directive(
            opening,
            i as u32 + 1,
            Entry::Open {
                account: account.into(),
                currencies: None,
                booking: Some(Booking::Fifo),
            },
        ));
    }
    for i in 0..count {
        let date = Date::new(
            2000 + (i / 336) as u16,
            1 + ((i / 28) % 12) as u8,
            1 + (i % 28) as u8,
        )
        .unwrap();
        let add = !fifo_reductions || i < LIVE_LOTS || i.is_multiple_of(2);
        let lot = posting(
            "Assets:Fund",
            Field::Known(ParsedAmount {
                number: Field::Known(if add { "1" } else { "-1" }.parse().unwrap()),
                currency: Field::Known("FUND".into()),
            }),
            Some(CostSpec {
                number_per: if add {
                    Field::Known((i % 5 + 1).to_string().parse().unwrap())
                } else {
                    Field::Missing
                },
                number_total: None,
                currency: if add {
                    Field::Known("USD".into())
                } else {
                    Field::Missing
                },
                date: None,
                label: None,
                merge: false,
            }),
        );
        entries.push(directive(
            date,
            i as u32 + 3,
            Entry::Transaction(TransactionData {
                flag: '*',
                payee: None,
                narration: String::new(),
                tags: Default::default(),
                links: Default::default(),
                postings: vec![lot, posting("Assets:Cash", Field::Missing, None)],
            }),
        ));
    }
    entries
}

fn measure(count: usize, fifo_reductions: bool) -> Duration {
    let entries = ledger(count, fifo_reductions);
    let options = Options::default();
    let start = Instant::now();
    let result = book(&entries, &options);
    let elapsed = start.elapsed();
    assert!(
        result.diagnostics.is_empty(),
        "{:?}",
        result.diagnostics.first()
    );
    assert_eq!(result.directives.len(), entries.len());
    if !fifo_reductions {
        return elapsed;
    }
    for reduction in 0..(count - LIVE_LOTS) / 2 {
        let matched = &result.directives[LIVE_LOTS + 3 + reduction * 2];
        let Entry::Transaction(tx) = &matched.entry else {
            panic!("expected booked transaction");
        };
        let cost = tx.postings[0].cost.as_ref().expect("FIFO matched lot");
        let acquisition = if reduction <= LIVE_LOTS {
            reduction
        } else {
            LIVE_LOTS + 2 * (reduction - LIVE_LOTS)
        };
        assert_eq!(cost.date, Some(entries[acquisition + 2].date));
    }
    elapsed
}

fn main() {
    for fifo_reductions in [false, true] {
        for count in [10_000, 100_000] {
            let workload = if fifo_reductions {
                format!("FIFO reductions, {LIVE_LOTS} live lots")
            } else {
                format!("acquisitions, {count} distinct lots")
            };
            let elapsed = measure(count, fifo_reductions);
            println!(
                "{count:>7} transactions, {workload}, {:.3} s, {:.0} transactions/s",
                elapsed.as_secs_f64(),
                count as f64 / elapsed.as_secs_f64(),
            );
        }
    }
}
