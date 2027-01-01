use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use superbean_types::{self as bc, *};

const SPAN: Span = Span { start: 0, end: 0 };

fn string(v: &Json) -> &str {
    v.as_str()
        .unwrap_or_else(|| panic!("expected a string: {v}"))
}

fn list(v: &Json) -> &[Json] {
    v.as_array()
        .unwrap_or_else(|| panic!("expected an array: {v}"))
}

fn decode<T: serde::de::DeserializeOwned>(v: &Json) -> T {
    serde_json::from_str(&v.to_string()).unwrap_or_else(|e| panic!("{v}: {e}"))
}

fn decimal(v: &Json) -> Decimal {
    string(v).parse().unwrap_or_else(|e| panic!("{v}: {e}"))
}

fn date(v: &Json) -> Date {
    let mut parts = string(v).split('-');
    Date::new(
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
        parts.next().unwrap().parse().unwrap(),
    )
    .unwrap()
}

fn optional<T>(v: &Json, f: impl FnOnce(&Json) -> T) -> Option<T> {
    (!v.is_null()).then(|| f(v))
}

fn field<T>(v: &Json, f: impl FnOnce(&Json) -> T) -> Field<T> {
    if v["missing"] == true {
        Field::Missing
    } else {
        Field::Known(f(v))
    }
}

fn amount(v: &Json) -> Amount {
    Amount {
        number: decimal(&v["number"]),
        currency: decode(&v["currency"]),
    }
}

fn parsed_amount(v: &Json) -> ParsedAmount {
    ParsedAmount {
        number: field(&v["number"], decimal),
        currency: field(&v["currency"], decode),
    }
}

fn metadata_value(v: &Json) -> bc::Value {
    match v {
        Json::Null => bc::Value::Null,
        Json::String(s) => bc::Value::String(s.clone()),
        Json::Bool(b) => bc::Value::Bool(*b),
        Json::Array(items) => bc::Value::List(items.iter().map(metadata_value).collect()),
        Json::Object(_) if v["type"] == "Amount" => bc::Value::Amount(amount(v)),
        Json::Object(items) => bc::Value::Dict(
            Metadata::try_from(
                items
                    .iter()
                    .map(|(key, v)| (key.clone(), metadata_value(v)))
                    .collect::<Vec<_>>(),
            )
            .unwrap(),
        ),
        Json::Number(_) => panic!("canonical numbers are strings: {v}"),
    }
}

fn metadata(v: &Json) -> (Option<Source>, Metadata) {
    let mut filename = None;
    let mut line = None;
    let mut fields = Vec::new();
    for pair in list(v) {
        match string(&pair[0]) {
            "filename" => filename = Some(string(&pair[1])),
            "lineno" => line = Some(string(&pair[1]).parse().unwrap()),
            name => fields.push((name.to_owned(), metadata_value(&pair[1]))),
        }
    }
    let source = match (filename, line) {
        (Some(filename), Some(line)) => Some(Source::file(filename, line)),
        (None, None) => None,
        _ => panic!("incomplete source metadata: {v}"),
    };
    (source, Metadata::try_from(fields).unwrap())
}

fn parsed_posting(v: &Json) -> ParsedPosting {
    let (source, meta) = optional(&v["meta"], metadata)
        .map(|(source, meta)| (source, Some(meta)))
        .unwrap_or_default();
    ParsedPosting {
        account: decode(&v["account"]),
        units: field(&v["units"], parsed_amount),
        cost: optional(&v["cost"], |v| CostSpec {
            number_per: field(&v["number_per"], decimal),
            number_total: optional(&v["number_total"], |v| field(v, decimal)),
            currency: field(&v["currency"], decode),
            date: optional(&v["date"], date),
            label: decode(&v["label"]),
            merge: decode(&v["merge"]),
        }),
        price: optional(&v["price"], |v| PriceSpec::Unit(parsed_amount(v))),
        flag: decode(&v["flag"]),
        meta,
        source,
        span: SPAN,
    }
}

fn custom_value(v: &Json) -> ValueType {
    let dtype = string(&v["dtype"]);
    let value = &v["value"];
    ValueType {
        dtype: dtype.to_owned(),
        value: match dtype {
            "Decimal" => bc::Value::Number(decimal(value)),
            "<AccountDummy>" => bc::Value::Account(decode(value)),
            "date" => bc::Value::Date(date(value)),
            _ => metadata_value(value),
        },
    }
}

pub fn parsed(v: &Json) -> Vec<ParsedDirective> {
    let mut directives: Vec<_> = list(v)
        .iter()
        .map(|v| {
            let (source, meta) = metadata(&v["meta"]);
            let account = || decode(&v["account"]);
            let currency = || decode(&v["currency"]);
            let entry = match string(&v["type"]) {
                "Open" => Entry::Open {
                    account: account(),
                    currencies: decode(&v["currencies"]),
                    booking: decode(&v["booking"]),
                },
                "Close" => Entry::Close { account: account() },
                "Commodity" => Entry::Commodity {
                    currency: currency(),
                },
                "Balance" => Entry::Balance {
                    account: account(),
                    amount: amount(&v["amount"]),
                    tolerance: optional(&v["tolerance"], decimal),
                    diff_amount: optional(&v["diff_amount"], amount),
                },
                "Pad" => Entry::Pad {
                    account: account(),
                    source_account: decode(&v["source_account"]),
                },
                "Note" => Entry::Note {
                    account: account(),
                    comment: decode(&v["comment"]),
                    tags: decode(&v["tags"]),
                    links: decode(&v["links"]),
                },
                "Document" => Entry::Document {
                    account: account(),
                    filename: decode(&v["filename"]),
                    tags: decode(&v["tags"]),
                    links: decode(&v["links"]),
                },
                "Event" => Entry::Event {
                    event_type: decode(&v["custom_type"]),
                    description: decode(&v["description"]),
                },
                "Price" => Entry::Price {
                    currency: currency(),
                    amount: amount(&v["amount"]),
                },
                "Query" => Entry::Query {
                    name: decode(&v["name"]),
                    query_string: decode(&v["query_string"]),
                },
                "Custom" => Entry::Custom {
                    custom_type: decode(&v["custom_type"]),
                    values: optional(&v["values"], |v| list(v).iter().map(custom_value).collect())
                        .unwrap_or_default(),
                },
                "Transaction" => Entry::Transaction(TransactionData {
                    flag: decode(&v["flag"]),
                    payee: decode(&v["payee"]),
                    narration: decode(&v["narration"]),
                    tags: decode(&v["tags"]),
                    links: decode(&v["links"]),
                    postings: list(&v["postings"]).iter().map(parsed_posting).collect(),
                }),
                other => panic!("unknown directive type: {other}"),
            };
            ParsedDirective {
                source: source.expect("directive source"),
                span: SPAN,
                meta,
                date: date(&v["date"]),
                entry,
            }
        })
        .collect();
    directives.sort_by_key(ParsedDirective::sort_key);
    directives
}

pub fn options(v: &Json) -> Options {
    // The parser can preserve nonnumeric long_string_maxlines. Booking never reads it.
    Options {
        booking_method: decode(&v["booking_method"]),
        inferred_tolerance_default: decode(&v["inferred_tolerance_default"]),
        inferred_tolerance_multiplier: decode(&v["inferred_tolerance_multiplier"]),
        tolerance_multiplier: decode(&v["tolerance_multiplier"]),
        infer_tolerance_from_cost: decode(&v["infer_tolerance_from_cost"]),
        use_precise_interpolation: decode(&v["use_precise_interpolation"]),
        account_rounding: decode(&v["account_rounding"]),
        ..Options::default()
    }
}

fn encode_amount(a: &Amount) -> Json {
    json!({"type": "Amount", "number": a.number, "currency": a.currency})
}

fn encode_cost(cost: &Cost) -> Json {
    json!({
        "type": "Cost",
        "number": cost.number,
        "currency": cost.currency,
        "date": cost.date.map(|date|date.to_string()),
        "label": cost.label,
    })
}

fn encode_value(v: &bc::Value) -> Json {
    match v {
        bc::Value::String(v) | bc::Value::Tag(v) | bc::Value::Opaque { text: v, .. } => json!(v),
        bc::Value::Account(v) => json!(v),
        bc::Value::Currency(v) => json!(v),
        bc::Value::Number(v) => json!(v),
        bc::Value::Amount(v) => encode_amount(v),
        bc::Value::Date(v) => json!(v.to_string()),
        bc::Value::Bool(v) => json!(v),
        bc::Value::Null => Json::Null,
        bc::Value::List(v) | bc::Value::Tuple(v) => {
            Json::Array(v.iter().map(encode_value).collect())
        }
        bc::Value::Dict(v) => Json::Object(
            v.iter()
                .map(|(k, v)| (k.to_owned(), encode_value(v)))
                .collect(),
        ),
    }
}

fn encode_meta(source: Option<&Source>, meta: Option<&Metadata>) -> Json {
    if source.is_none() && meta.is_none() {
        return Json::Null;
    }
    let mut pairs = Vec::new();
    if let Some(source) = source {
        pairs.push(json!(["filename", source.filename]));
        pairs.push(json!(["lineno", source.line.to_string()]));
    }
    if let Some(meta) = meta {
        pairs.extend(
            meta.iter()
                .map(|(key, value)| json!([key, encode_value(value)])),
        );
    }
    Json::Array(pairs)
}

fn encode_posting(p: &Posting) -> Json {
    json!({
        "type": "Posting",
        "account": p.account,
        "units": encode_amount(&p.units),
        "cost": p.cost.as_ref().map(encode_cost),
        "price": p.price.as_ref().map(encode_amount),
        "flag": p.flag,
        "meta": encode_meta(p.source.as_ref(), p.meta.as_ref()),
    })
}

pub fn booked(d: &BookedDirective) -> Json {
    let mut value = match &d.entry {
        Entry::Open {
            account,
            currencies,
            booking,
        } => {
            json!({"type": "Open", "account": account, "currencies": currencies, "booking": booking})
        }
        Entry::Close { account } => json!({"type": "Close", "account": account}),
        Entry::Commodity { currency } => json!({"type": "Commodity", "currency": currency}),
        Entry::Balance {
            account,
            amount,
            tolerance,
            diff_amount,
        } => json!({
            "type": "Balance", "account": account, "amount": encode_amount(amount),
            "tolerance": tolerance, "diff_amount": diff_amount.as_ref().map(encode_amount),
        }),
        Entry::Pad {
            account,
            source_account,
        } => {
            json!({"type": "Pad", "account": account, "source_account": source_account})
        }
        Entry::Note {
            account,
            comment,
            tags,
            links,
        } => {
            json!({"type": "Note", "account": account, "comment": comment, "tags": tags, "links": links})
        }
        Entry::Document {
            account,
            filename,
            tags,
            links,
        } => {
            json!({"type": "Document", "account": account, "filename": filename, "tags": tags, "links": links})
        }
        Entry::Event {
            event_type,
            description,
        } => {
            json!({"type": "Event", "custom_type": event_type, "description": description})
        }
        Entry::Price { currency, amount } => {
            json!({"type": "Price", "currency": currency, "amount": encode_amount(amount)})
        }
        Entry::Query { name, query_string } => {
            json!({"type": "Query", "name": name, "query_string": query_string})
        }
        Entry::Custom {
            custom_type,
            values,
        } => {
            let values: Vec<_> = values.iter().map(|v| {
                json!({"type": "ValueType", "value": encode_value(&v.value), "dtype": v.dtype})
            }).collect();
            json!({"type": "Custom", "custom_type": custom_type, "values": (!values.is_empty()).then_some(values)})
        }
        Entry::Transaction(tx) => {
            let postings: Vec<_> = tx.postings.iter().map(encode_posting).collect();
            json!({
                "type": "Transaction", "flag": tx.flag, "payee": tx.payee,
                "narration": tx.narration, "tags": tx.tags, "links": tx.links, "postings": postings,
            })
        }
    };
    value["date"] = json!(d.date.to_string());
    value["meta"] = encode_meta(Some(&d.source), Some(&d.meta));
    value
}

pub fn inventories(directives: &[BookedDirective]) -> (Json, Json) {
    let mut inventories = BTreeMap::<Account, Inventory>::new();
    for directive in directives {
        if let Entry::Transaction(tx) = &directive.entry {
            for p in &tx.postings {
                inventories
                    .entry(p.account.clone())
                    .or_default()
                    .add_amount(p.units.clone(), p.cost.clone())
                    .unwrap();
            }
        }
    }
    let mut lots = serde_json::Map::new();
    let mut balances = serde_json::Map::new();
    for (account, inventory) in inventories {
        let mut summed = Inventory::default();
        for lot in inventory.iter() {
            summed.add_amount(lot.units.clone(), None).unwrap();
        }
        lots.insert(
            account.to_string(),
            encode_inventory(
                inventory
                    .iter()
                    .map(|lot| (&lot.units, lot.cost.as_ref().map(encode_cost))),
            ),
        );
        balances.insert(
            account.to_string(),
            encode_inventory(summed.iter().map(|p| (&p.units, None))),
        );
    }
    (Json::Object(lots), Json::Object(balances))
}

fn encode_inventory<'a>(positions: impl Iterator<Item = (&'a Amount, Option<Json>)>) -> Json {
    let mut positions: Vec<_> = positions
        .map(|(units, cost)| json!({"type": "Position", "cost": cost, "units": encode_amount(units)}))
        .collect();
    positions.sort_by_key(Json::to_string);
    Json::Array(positions)
}

pub fn decimal_eq(expected: &Json, actual: &Json) -> bool {
    let (Some(expected), Some(actual)) = (expected.as_str(), actual.as_str()) else {
        return false;
    };
    match (expected.parse::<Decimal>(), actual.parse::<Decimal>()) {
        (Ok(expected), Ok(actual)) => expected.exact_eq(&actual),
        _ => false,
    }
}
