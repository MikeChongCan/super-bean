use serde_json::Value;
use superbean_booking::{
    prices::{self, PriceMap},
    realization, summarize,
};
use superbean_types::*;

fn day(d: u8) -> Date {
    Date::new(2000, 1, d).unwrap()
}

fn parse_date(v: &Value) -> Date {
    let d = v.as_str().unwrap().as_bytes();
    let num = |i: usize| (d[i] - b'0') * 10 + d[i + 1] - b'0';
    Date::new(u16::from(num(0)) * 100 + u16::from(num(2)), num(5), num(8)).unwrap()
}

fn string(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn amount(v: &Value) -> Amount {
    Amount {
        currency: string(&v["currency"]).into(),
        number: string(&v["number"]).parse().unwrap(),
    }
}

fn entries(json: &str) -> Vec<Directive> {
    let snapshot: Value = serde_json::from_str(json).unwrap();
    snapshot["load"]["directives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            let account = || string(&v["account"]).into();
            let entry = match string(&v["type"]) {
                "Open" => Entry::Open {
                    account: account(),
                    currencies: None,
                    booking: None,
                },
                "Close" => Entry::Close { account: account() },
                "Note" => Entry::Note {
                    account: account(),
                    comment: string(&v["comment"]).into(),
                    tags: Default::default(),
                    links: Default::default(),
                },
                "Pad" => Entry::Pad {
                    account: account(),
                    source_account: string(&v["source_account"]).into(),
                },
                "Balance" => Entry::Balance {
                    account: account(),
                    amount: amount(&v["amount"]),
                    tolerance: None,
                    diff_amount: (!v["diff_amount"].is_null()).then(|| amount(&v["diff_amount"])),
                },
                "Custom" => Entry::Custom {
                    custom_type: string(&v["custom_type"]).into(),
                    values: v["values"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|arg| {
                            let dtype = string(&arg["dtype"]);
                            let value = string(&arg["value"]);
                            ValueType {
                                dtype: dtype.into(),
                                value: if dtype == "<AccountDummy>" {
                                    superbean_types::Value::Account(value.into())
                                } else {
                                    superbean_types::Value::String(value.into())
                                },
                            }
                        })
                        .collect(),
                },
                "Price" => Entry::Price {
                    currency: string(&v["currency"]).into(),
                    amount: amount(&v["amount"]),
                },
                "Transaction" => Entry::Transaction(Transaction {
                    narration: string(&v["narration"]).into(),
                    flag: string(&v["flag"]).chars().next().unwrap(),
                    payee: None,
                    tags: Default::default(),
                    links: Default::default(),
                    postings: v["postings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|p| Posting {
                            account: string(&p["account"]).into(),
                            units: amount(&p["units"]),
                            cost: (!p["cost"].is_null()).then(|| Cost {
                                number: string(&p["cost"]["number"]).parse().unwrap(),
                                currency: string(&p["cost"]["currency"]).into(),
                                date: (!p["cost"]["date"].is_null())
                                    .then(|| parse_date(&p["cost"]["date"])),
                                label: None,
                            }),
                            price: (!p["price"].is_null()).then(|| amount(&p["price"])),
                            flag: None,
                            meta: None,
                            source: None,
                            span: None,
                        })
                        .collect(),
                }),
                t => panic!("unexpected directive {t}"),
            };
            Directive {
                source: Source::file(
                    string(&v["meta"][0][1]),
                    string(&v["meta"][1][1]).parse().unwrap(),
                ),
                span: None,
                meta: Default::default(),
                date: parse_date(&v["date"]),
                entry,
            }
        })
        .collect()
}

#[test]
fn price_1_same_day_inverse_and_cost_precedence() {
    let entries = entries(include_str!(
        "../../../tests/expected/booking/PRICE-1-good.json"
    ));
    let prices = PriceMap::build(&entries).unwrap();
    let (hool, usd, eur, cad) = ("HOOL".into(), "USD".into(), "EUR".into(), "CAD".into());
    assert_eq!(
        prices.get(&hool, &usd, Some(day(5))).unwrap().1.to_string(),
        "10"
    );
    assert_eq!(
        prices.get(&usd, &hool, None).unwrap().1.to_string(),
        "0.125"
    );
    assert!(prices.get(&cad, &eur, None).is_none());
    assert_eq!(prices.get(&hool, &usd, Some(day(4))), None);
    let Entry::Transaction(tx) = &entries[5].entry else {
        panic!("expected lot")
    };
    let mut lot = tx.postings[0].clone();
    lot.price = Some(Amount {
        number: "200".parse().unwrap(),
        currency: cad.clone(),
    });
    assert_eq!(prices::weight(&lot).unwrap().number.to_string(), "14");
    assert_eq!(
        prices.value(&lot, Some(day(5))).unwrap().number.to_string(),
        "20"
    );
    assert_eq!(prices.value(&lot, Some(day(4))).unwrap(), lot.units);
    assert_eq!(
        prices.convert_position(&lot, &cad, None).unwrap(),
        lot.units
    );
}

#[test]
fn real_1_parent_and_child_have_separate_balances() {
    let entries = entries(include_str!(
        "../../../tests/expected/booking/REAL-1-good.json"
    ));
    let tree = realization::realize(&entries, [&Account::from("Assets:Unopened:Empty")]).unwrap();
    let assets = tree.get(&"Assets".into()).unwrap();
    assert_eq!(assets.balance.iter().len(), 0);
    assert_eq!(assets.total_balance(false).unwrap().iter().len(), 3);
    assert_eq!(
        tree.get(&"Assets:Unopened:Empty".into())
            .unwrap()
            .postings
            .len(),
        0
    );
    let broker = tree.get(&"Assets:Broker".into()).unwrap();
    assert_eq!(broker.balance.iter().len(), 1);
    assert_eq!(broker.total_balance(true).unwrap().iter().len(), 1);
    assert_eq!(broker.total_balance(false).unwrap().iter().len(), 2);
    let cash = tree.get(&"Assets:Cash".into()).unwrap();
    assert_eq!(
        cash.balance.iter().next().unwrap().units.number.to_string(),
        "76"
    );
    assert_eq!(cash.postings.len(), 7);
    assert_eq!(
        tree.get(&"Equity:Opening".into()).unwrap().postings.len(),
        3
    );
    assert!(tree.get(&"Equity:Other".into()).is_none());
    let expenses = tree.get(&"Expenses:Food".into()).unwrap();
    assert_eq!(expenses.postings.len(), 2);
}

#[test]
fn sum_1_period_boundaries_and_conversion_postings() {
    let entries = entries(include_str!(
        "../../../tests/expected/booking/SUM-1-good.json"
    ));
    let options = Options::default();
    let (opened, index) = summarize::open_opt(&entries, day(10), &options).unwrap();
    assert_eq!(index, 10);
    assert_eq!(opened.len(), 11);
    assert_eq!(opened[index], entries[entries.len() - 1]);
    let (closed, index) = summarize::close_opt(&entries, Some(day(10)), &options).unwrap();
    assert_eq!(index, 12);
    let conversion = &closed[index];
    assert_eq!(conversion.date, day(9));
    assert_eq!(conversion.source, Source::plugin("<conversions>", -1));
    let Entry::Transaction(tx) = &conversion.entry else {
        panic!("expected conversion")
    };
    assert_eq!(tx.flag, 'C');
    assert_eq!(
        tx.narration,
        "Conversion for (-38 USD, 12 CAD, 2 HOOL {7 USD, 2000-01-03})"
    );
    assert_eq!(
        tx.postings
            .iter()
            .map(|p| p.units.number.to_string())
            .collect::<Vec<_>>(),
        ["24", "-12"]
    );
    assert!(
        tx.postings
            .iter()
            .all(|p| p.price.as_ref().unwrap().number.is_zero())
    );
    let (cleared, index) = summarize::clear_opt(&entries, Some(day(10)), &options).unwrap();
    assert_eq!(index, entries.len());
    assert_eq!(cleared.len(), entries.len() + 1);
    let (clamped, index) = summarize::clamp_opt(&entries, day(4), day(10), &options).unwrap();
    assert_eq!(index, 7);
    assert_eq!(clamped.len(), 14);
    assert_eq!(summarize::truncate(&entries, day(10)).len(), 12);
}

#[test]
fn price_1_missing_direct_quote_zero_and_one_hop() {
    let entries = entries(include_str!(
        "../../../tests/expected/booking/PRICE-1-bad.json"
    ));
    let prices = PriceMap::build(&entries).unwrap();
    let (usd, cad, xcc, xbb) = ("USD".into(), "CAD".into(), "XCC".into(), "XBB".into());
    assert_eq!(prices.get(&cad, &cad, None).unwrap().1.to_string(), "1");
    assert_eq!(prices.get(&cad, &usd, None).unwrap().1.to_string(), "0");
    assert_eq!(prices.get(&usd, &cad, None), None);
    assert_eq!(prices.forward_pairs()[0], (cad, usd));
    let amount = Amount {
        number: "1.863454998625784130672505702".parse().unwrap(),
        currency: "XAA".into(),
    };
    assert_eq!(
        prices.convert_amount(&amount, &xcc, None, &[]).unwrap(),
        amount
    );
    assert_eq!(
        prices
            .convert_amount(&amount, &xcc, None, &[xbb])
            .unwrap()
            .number
            .to_string(),
        "67.31801132563399988369083514"
    );
}

#[test]
fn real_1_missing_open_does_not_erase_postings() {
    let entries = entries(include_str!(
        "../../../tests/expected/booking/REAL-1-bad.json"
    ));
    let tree = realization::realize(&entries, []).unwrap();
    let cash = tree.get(&"Assets:Missing:Cash".into()).unwrap();
    assert_eq!(cash.postings.len(), 2);
    assert_eq!(
        cash.balance.iter().next().unwrap().units.number.to_string(),
        "1"
    );
}

#[test]
fn sum_1_close_excludes_cutoff_and_balances_unbalanced_transactions() {
    let entries = entries(include_str!(
        "../../../tests/expected/booking/SUM-1-bad.json"
    ));
    let options = Options::default();
    let (closed, index) = summarize::close_opt(&entries, Some(day(4)), &options).unwrap();
    assert_eq!(closed.len(), index);
    let (closed, index) = summarize::close_opt(&entries, None, &options).unwrap();
    assert_eq!(closed.len(), index + 1);
    assert_eq!(closed[index].date, day(4));
    let Entry::Transaction(tx) = &closed[index].entry else {
        panic!("expected conversion")
    };
    assert_eq!(
        tx.postings
            .iter()
            .map(|p| p.units.number.to_string())
            .collect::<Vec<_>>(),
        ["-1", "1"]
    );
}

#[test]
fn price_1_projection_uses_exchange_observation_date_for_collisions() {
    let entries = entries(include_str!(
        "../../../tests/expected/booking/PRICE-1-good.json"
    ));
    let prices = PriceMap::build(&entries).unwrap();
    let (aaa, bbb, ccc) = ("AAA".into(), "BBB".into(), "CCC".into());
    let projected = prices.project(&bbb, &ccc, None).unwrap();
    assert_eq!(
        projected
            .all(&aaa, &ccc)
            .iter()
            .map(|(date, number)| (*date, number.to_string()))
            .collect::<Vec<_>>(),
        [
            (day(12), "1".into()),
            (day(12), "8".into()),
            (day(13), "9".into())
        ]
    );
    assert_eq!(prices.all(&aaa, &ccc).len(), 2);
}
