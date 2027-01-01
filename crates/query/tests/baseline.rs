use serde_json::{Value as J, json};
use std::io::BufRead;
use superbean_query::{QueryValue as V, execute};
use superbean_types::*;

fn s(x: &J) -> &str {
    x.as_str().unwrap()
}
fn date(x: &J) -> Date {
    let mut p = s(x).split('-');
    Date::new(
        p.next().unwrap().parse().unwrap(),
        p.next().unwrap().parse().unwrap(),
        p.next().unwrap().parse().unwrap(),
    )
    .unwrap()
}
fn amount(x: &J) -> Amount {
    Amount {
        number: s(&x["number"]).parse().unwrap(),
        currency: s(&x["currency"]).into(),
    }
}
fn value(x: &J) -> Value {
    match x {
        J::Bool(b) => Value::Bool(*b),
        J::Null => Value::Null,
        J::String(s) => Value::String(s.clone()),
        J::Object(o) => Value::Dict(
            o.iter()
                .map(|(k, v)| (k.clone(), value(v)))
                .collect::<Vec<_>>()
                .try_into()
                .unwrap(),
        ),
        _ => panic!("{x}"),
    }
}
fn metadata(x: &J) -> (Source, Metadata) {
    let pairs = x.as_array().unwrap();
    let src = Source::file(s(&pairs[0][1]), s(&pairs[1][1]).parse().unwrap());
    (
        src,
        pairs[2..]
            .iter()
            .map(|p| {
                let key = s(&p[0]);
                let v = if key == "__tolerances__" {
                    Value::Dict(
                        p[1].as_object()
                            .unwrap()
                            .iter()
                            .map(|(k, n)| (k.clone(), Value::Number(s(n).parse().unwrap())))
                            .collect::<Vec<_>>()
                            .try_into()
                            .unwrap(),
                    )
                } else {
                    value(&p[1])
                };
                (key.to_owned(), v)
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
    )
}
fn posting(x: &J) -> Posting {
    let (source, meta) = metadata(&x["meta"]);
    Posting {
        source: Some(source),
        meta: Some(meta),
        span: None,
        account: s(&x["account"]).into(),
        units: amount(&x["units"]),
        price: x["price"].as_object().map(|_| amount(&x["price"])),
        flag: x["flag"].as_str().and_then(|s| s.chars().next()),
        cost: x["cost"].as_object().map(|c| Cost {
            currency: s(&c["currency"]).into(),
            number: s(&c["number"]).parse().unwrap(),
            date: c["date"].as_str().map(|_| date(&c["date"])),
            label: c["label"].as_str().map(str::to_owned),
        }),
    }
}
fn directive(x: &J) -> Directive {
    let (source, meta) = metadata(&x["meta"]);
    let account = || Account::from(s(&x["account"]));
    let strings = |k: &str| serde_json::from_value(x[k].clone()).unwrap();
    let entry = match s(&x["type"]) {
        "Transaction" => Entry::Transaction(Transaction {
            flag: s(&x["flag"]).chars().next().unwrap(),
            payee: x["payee"].as_str().map(str::to_owned),
            narration: s(&x["narration"]).to_owned(),
            tags: strings("tags"),
            links: strings("links"),
            postings: x["postings"]
                .as_array()
                .unwrap()
                .iter()
                .map(posting)
                .collect(),
        }),
        "Open" => Entry::Open {
            account: account(),
            currencies: serde_json::from_value(x["currencies"].clone()).unwrap(),
            booking: serde_json::from_value(x["booking"].clone()).unwrap(),
        },
        "Close" => Entry::Close { account: account() },
        "Commodity" => Entry::Commodity {
            currency: s(&x["currency"]).into(),
        },
        "Price" => Entry::Price {
            currency: s(&x["currency"]).into(),
            amount: amount(&x["amount"]),
        },
        "Custom" if x["values"].is_null() => Entry::Custom {
            custom_type: s(&x["custom_type"]).into(),
            values: vec![],
        },
        "Query" => Entry::Query {
            name: s(&x["name"]).into(),
            query_string: s(&x["query_string"]).into(),
        },
        "Balance" => Entry::Balance {
            account: account(),
            amount: amount(&x["amount"]),
            tolerance: x["tolerance"].as_str().map(|s| s.parse().unwrap()),
            diff_amount: x["diff_amount"]
                .as_object()
                .map(|_| amount(&x["diff_amount"])),
        },
        "Note" => Entry::Note {
            account: account(),
            comment: s(&x["comment"]).into(),
            tags: strings("tags"),
            links: strings("links"),
        },
        "Document" => Entry::Document {
            account: account(),
            filename: s(&x["filename"]).into(),
            tags: strings("tags"),
            links: strings("links"),
        },
        "Event" => Entry::Event {
            event_type: s(&x["custom_type"]).into(),
            description: s(&x["description"]).into(),
        },
        other => panic!("{other}"),
    };
    Directive {
        source,
        meta,
        date: date(&x["date"]),
        span: None,
        entry,
    }
}
fn fmt_date(d: Date) -> String {
    let (y, m, d) = d.ymd();
    format!("{y:04}-{m:02}-{d:02}")
}
fn encode(v: &V, raw: &[J]) -> J {
    let enc = |v: &V| encode(v, raw);
    match v {
        V::Null => J::Null,
        V::Bool(b) => json!(b),
        V::Str(s) => json!(s),
        V::Int(i) => json!(i.to_string()),
        V::BigInt(i) => json!(i.to_string()),
        V::Dec(d) => json!(d.to_string()),
        V::Date(d) => json!(fmt_date(*d)),
        V::Amount(a) => {
            json!({"type":"Amount","number":a.number.to_string(),"currency":a.currency})
        }
        V::Cost(c) => {
            json!({"type":"Cost","number":c.number.to_string(),"currency":c.currency,"date":c.date.map(fmt_date),"label":c.label})
        }
        V::Position(p) => {
            json!({"type":"Position","units":enc(&V::Amount(p.units.clone())),"cost":p.cost.clone().map(|c|enc(&V::Cost(c)))})
        }
        V::Inventory(i) => {
            let mut out: Vec<_> = i.iter().map(|p| enc(&V::Position(p.clone()))).collect();
            out.sort_by_key(J::to_string);
            J::Array(out)
        }
        V::Set(s) | V::FrozenSet(s) => json!(s),
        V::List(l) | V::Tuple(l) => J::Array(l.iter().map(enc).collect()),
        V::Entry(d) => raw
            .iter()
            .find(|j| directive(j) == **d)
            .expect("returned changed directive")
            .clone(),
        V::OrderedDict(m) => m.iter().map(|(k, v)| (k.clone(), enc(v))).collect(),
        V::Dict(m) => m.iter().map(|(k, v)| (k.clone(), enc(v))).collect(),
        V::Booking(b) => json!(b),
        V::Interval(m, d, monday) => {
            let mut parts = vec![];
            for (name, n) in [("years", m / 12), ("months", m % 12), ("days", *d)] {
                if n != 0 {
                    parts.push(format!("{name}={n:+}"))
                }
            }
            if *monday {
                parts.push("weekday=MO(-1)".into());
            }
            json!(format!("relativedelta({})", parts.join(", ")))
        }
        V::Posting(_) => panic!("unexpected standalone posting"),
    }
}
fn check(data: &J) -> (usize, usize) {
    let raw = data["directives"].as_array().unwrap();
    // Hashing needs the real metadata order, which is lost in canonical JSON.
    let entries = if let Some(source) = data["source"].as_str() {
        let mut parsed = superbean_syntax::parse("<string>", source.as_bytes(), Default::default());
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        parsed.directives.sort_by_key(|d| d.sort_key());
        let mut booked = superbean_booking::book(&parsed.directives, &parsed.options);
        assert!(booked.diagnostics.is_empty(), "{:?}", booked.diagnostics);
        booked.directives.sort_by_key(Directive::sort_key);
        booked.directives
    } else {
        raw.iter().map(directive).collect()
    };
    let today = data
        .get("today")
        .map(date)
        .unwrap_or(Date::new(2020, 1, 1).unwrap());
    let mut bad = 0;
    let qs = data["queries"].as_array().unwrap();
    for q in qs {
        let sql = s(&q["sql"]);
        let res = execute(sql, &entries, &Options::default(), today);
        let ok = match &res {
            Err(e) => q["error"] == e.kind,
            Ok(out) => {
                let cols: Vec<_> = out
                    .columns
                    .iter()
                    .map(|c| json!([c.name, c.datatype]))
                    .collect();
                let mut rows: Vec<J> = out
                    .rows
                    .iter()
                    .map(|r| J::Array(r.iter().map(|v| encode(v, raw)).collect()))
                    .collect();
                let mut expected = q["rows"].as_array().cloned().unwrap_or_default();
                if q["ordered"] != true {
                    rows.sort_by_key(J::to_string);
                    expected.sort_by_key(J::to_string);
                }
                q.get("error").is_none() && q["columns"] == json!(cols) && rows == expected
            }
        };
        if !ok {
            bad += 1;
            if bad <= 3 {
                eprintln!("DIFF {sql}\nexpected {q}\nactual {res:?}")
            }
        }
    }
    (qs.len(), bad)
}
fn check_pair(rule: &str) -> usize {
    ["good", "bad"]
        .into_iter()
        .map(|suffix| {
            let path = format!("../../tests/expected/bql/{rule}-{suffix}.json");
            let data: J = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            check(&data["load"]).1
        })
        .sum()
}

#[test]
fn bql_20_duplicate_open_and_close_use_the_first_dates() {
    let data: J = serde_json::from_str(include_str!(
        "../../../tests/expected/bql/BQL-20-duplicates.json"
    ))
    .unwrap();
    assert_eq!(check(&data["load"]), (1, 0));
}

#[test]
fn bql_1_through_22_load_snapshots() {
    assert_eq!(
        (1..=22)
            .map(|n| check_pair(&format!("BQL-{n}")))
            .sum::<usize>(),
        0
    );
}

#[test]
fn date_1_dec_1_width_1_re_2_load_snapshots() {
    assert_eq!(
        ["DATE-1", "DEC-1", "WIDTH-1", "RE-2"]
            .into_iter()
            .map(check_pair)
            .sum::<usize>(),
        0
    );
}

#[test]
#[ignore = "pipe gen_bql.py JSON lines into this test"]
fn generated() {
    let (mut total, mut bad) = (0, 0);
    for line in std::io::stdin().lock().lines() {
        let data: J = serde_json::from_str(&line.unwrap()).unwrap();
        let (n, e) = check(&data);
        total += n;
        bad += e;
    }
    println!("{total} queries, {bad} differences");
    assert!(total > 0);
    assert_eq!(bad, 0)
}
#[test]
#[ignore = "release benchmark"]
fn scan_100k() {
    let data: J =
        serde_json::from_str(include_str!("../../../tests/expected/bql/BQL-13-good.json")).unwrap();
    let entries: Vec<_> = data["load"]["directives"]
        .as_array()
        .unwrap()
        .iter()
        .map(directive)
        .filter(|d| matches!(d.entry, Entry::Transaction(_)))
        .cycle()
        .take(50000)
        .collect();
    let mut times = vec![];
    for _ in 0..20 {
        let start = std::time::Instant::now();
        let result = execute(
            "select account,sum(number),count(*) where number > 0 group by account",
            &entries,
            &Options::default(),
            Date::new(2020, 1, 1).unwrap(),
        )
        .unwrap();
        times.push(start.elapsed());
        assert_eq!(result.rows[0][2], V::Int(50000));
    }
    times.sort();
    println!(
        "median {:?}, p95 {:?}, max {:?}",
        times[9], times[18], times[19]
    );
    assert!(times[18].as_millis() < 200);
}

#[test]
fn bql_13_generated_sample() {
    assert_eq!(
        check(&serde_json::from_str(include_str!("data/generated.jsonl")).unwrap()),
        (8, 0)
    );
}

#[test]
fn bql_8_9_booking_contract() {
    use std::cell::Cell;
    use superbean_query::{Ledger, Period, execute_with};
    struct Quotes {
        passed: Cell<Option<Period>>,
    }
    impl Ledger for Quotes {
        fn price(&self, a: &Currency, b: &Currency, date: Option<Date>) -> Option<Decimal> {
            assert_eq!(
                (a.as_str(), b.as_str(), date),
                ("XYZ", "USD", Some(Date::new(2020, 1, 2).unwrap()))
            );
            Some("1.50".parse().unwrap())
        }
        fn period(
            &self,
            entries: &[Directive],
            p: Period,
            _: &Options,
        ) -> superbean_query::Result<Vec<Directive>> {
            self.passed.set(Some(p));
            Ok(entries.to_vec())
        }
    }
    let ledger = Quotes {
        passed: Cell::new(None),
    };
    let today = Date::new(2020, 1, 2).unwrap();
    let result = execute_with(
        "select getprice('XYZ','USD',today()) from #",
        &[],
        &Options::default(),
        today,
        &ledger,
    )
    .unwrap();
    assert_eq!(result.rows, vec![vec![V::Dec("1.50".parse().unwrap())]]);
    execute_with(
        "select account from open on 2020-01-02 close on 2020-01-03 clear",
        &[],
        &Options::default(),
        today,
        &ledger,
    )
    .unwrap();
    assert_eq!(
        ledger.passed.get(),
        Some(Period {
            open: Some(today),
            close: Some(Date::new(2020, 1, 3).unwrap()),
            clear: true,
            close_at_end: false
        })
    );
}

#[test]
fn bql_12_id_includes_ordered_tolerances() {
    let parsed = superbean_syntax::parse(
        "<string>",
        include_bytes!("../../../tests/ledgers/bql/BQL-12-good.bean"),
        Default::default(),
    );
    let booked = superbean_booking::book(&parsed.directives, &parsed.options);
    let result = execute(
        "select id from #postings order by lineno limit 1",
        &booked.directives,
        &parsed.options,
        Date::new(2020, 1, 1).unwrap(),
    )
    .unwrap();
    assert_eq!(
        result.rows[0][0],
        V::Str("eb867cd79c8b71116449fb65b357c320".into())
    );
}

#[test]
fn bql_17_order_tags_then_narration() {
    let data: J =
        serde_json::from_str(include_str!("../../../tests/expected/bql/BQL-17-good.json")).unwrap();
    let template = directive(&data["load"]["directives"][2]);
    let mut seed = 42_u64;
    let mut entries = Vec::new();
    let mut expected = Vec::new();
    for i in 0..3000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut entry = template.clone();
        let Entry::Transaction(tx) = &mut entry.entry else {
            panic!()
        };
        tx.narration = i.to_string();
        tx.tags = (0..8)
            .filter(|bit| seed >> 32 & (1 << bit) != 0)
            .map(|bit| bit.to_string())
            .collect();
        for _ in &tx.postings {
            expected.push((tx.tags.len(), tx.tags.clone(), tx.narration.clone()));
        }
        entries.push(entry);
    }
    expected.sort();
    let output = execute(
        "select tags, narration order by tags, narration",
        &entries,
        &Options::default(),
        template.date,
    )
    .unwrap();
    assert_eq!(output.rows.len(), expected.len());
    for (row, (_, tags, name)) in output.rows.into_iter().zip(expected) {
        assert_eq!(row, [V::FrozenSet(tags), V::Str(name)]);
    }
}
