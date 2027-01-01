mod support;

use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader},
    path::Path,
};
use superbean_booking::book;
use superbean_types::Diagnostic;

fn diagnostic_key(v: &Value) -> Value {
    json!([v["class"], v["file"], v["line"]])
}

fn diagnostics(actual: &[Diagnostic]) -> Vec<Value> {
    let mut groups: Vec<(Value, usize)> = Vec::new();
    for d in actual {
        let key = json!([d.class(), d.source.filename, d.source.line.to_string()]);
        if let Some((_, count)) = groups.iter_mut().find(|(k, _)| *k == key) {
            *count += 1;
        } else {
            groups.push((key, 1));
        }
    }
    groups
        .into_iter()
        .flat_map(|(key, count)| std::iter::repeat_n(key, count))
        .collect()
}

fn expected_diagnostics(pair: &Value) -> Vec<Value> {
    let mut parse_errors = pair["parse"]["errors"].as_array().unwrap().clone();
    let errors = pair["book"]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|error| {
            if let Some(i) = parse_errors.iter().position(|e| e == error) {
                parse_errors.remove(i);
                None
            } else {
                Some(diagnostic_key(error))
            }
        })
        .collect();
    assert!(
        parse_errors.is_empty(),
        "book snapshot must include parse diagnostics"
    );
    errors
}

fn short(v: &Value) -> String {
    let text = v.to_string();
    let mut chars = text.chars();
    let mut prefix: String = chars.by_ref().take(240).collect();
    if chars.next().is_some() {
        prefix.push_str("...");
    }
    prefix
}

fn difference(path: &str, expected: &Value, actual: &Value) -> Option<String> {
    if expected == actual {
        return None;
    }
    match (expected, actual) {
        (Value::Array(e), Value::Array(a)) => {
            for (i, (e, a)) in e.iter().zip(a).enumerate() {
                let item = if e.get(0).and_then(Value::as_str) == Some("__tolerances__") {
                    format!("{path}[{i}].__tolerances__")
                } else {
                    format!("{path}[{i}]")
                };
                if let Some(diff) = difference(&item, e, a) {
                    return Some(diff);
                }
            }
            (e.len() != a.len())
                .then(|| format!("{path}.length expected {}, got {}", e.len(), a.len()))
        }
        (Value::Object(e), Value::Object(a)) if e.keys().eq(a.keys()) => e
            .iter()
            .find_map(|(key, e)| difference(&format!("{path}.{key}"), e, &a[key])),
        _ if (path.ends_with(".number")
            || path.ends_with(".tolerance")
            || path.contains(".__tolerances__[1]."))
            && support::decimal_eq(expected, actual) =>
        {
            None
        }
        _ => Some(format!(
            "{path} expected {}, got {}",
            short(expected),
            short(actual)
        )),
    }
}

fn compare(pair: &Value) -> Option<String> {
    let parsed = support::parsed(&pair["parse"]["directives"]);
    let options = support::options(&pair["parse"]["options"]);
    let result = book(&parsed, &options);
    for error in &result.diagnostics {
        if error.class() == "ReductionError" {
            assert!(error.plugin_class.is_none());
            assert_eq!(error.code.id(), "reduction");
        }
    }
    let expected = &pair["book"];
    let mut actual_directives =
        Value::Array(result.directives.iter().map(support::booked).collect());
    for u in &result.unresolved {
        if u.booked {
            let i = result
                .directives
                .iter()
                .position(|d| d.source == u.transaction)
                .unwrap();
            let Some(superbean_types::PriceSpec::Unit(q)) = &u.posting.price else {
                panic!()
            };
            let superbean_types::Field::Known(currency) = &q.currency else {
                panic!()
            };
            assert_eq!(q.number, superbean_types::Field::Missing);
            actual_directives[i]["postings"][u.index]["price"] =
                json!({"type":"Amount","currency":currency,"number":{"missing":true}});
        }
    }
    let diagnostic_diff = difference(
        "errors",
        &json!(expected_diagnostics(pair)),
        &json!(diagnostics(&result.diagnostics)),
    );
    let directive_diff = difference("directives", &expected["directives"], &actual_directives);
    match (diagnostic_diff, directive_diff) {
        (Some(errors), Some(directives)) => return Some(format!("{errors}. {directives}")),
        (Some(diff), None) | (None, Some(diff)) => return Some(diff),
        (None, None) => {}
    }
    let (inventory, balances) = support::inventories(&result.directives);
    difference("inventory", &expected["inventory"], &inventory)
        .or_else(|| difference("balances", &expected["balances"], &balances))
}

fn compare_case(pair: &Value, name: &str, failures: &mut usize) {
    let outcome = std::panic::catch_unwind(|| compare(pair));
    let diff = match outcome {
        Ok(None) => return,
        Ok(Some(diff)) => diff,
        Err(payload) => payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(ToString::to_string))
            .unwrap_or_else(|| "comparison panicked".to_owned()),
    };
    if *failures < 24 {
        eprintln!("{name}: {diff}");
    }
    *failures += 1;
}

#[test]
fn canonical_ledgers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut ledgers = Vec::new();
    for area in fs::read_dir(root.join("tests/ledgers")).unwrap() {
        let area = area.unwrap();
        if area.file_type().unwrap().is_dir() {
            for ledger in fs::read_dir(area.path()).unwrap() {
                let ledger = ledger.unwrap().path();
                if ledger.extension().is_some_and(|ext| ext == "bean") {
                    ledgers.push(ledger);
                }
            }
        }
    }
    ledgers.sort();
    assert!(!ledgers.is_empty());

    let mut failures = 0;
    for ledger in &ledgers {
        let path = ledger.strip_prefix(root.join("tests/ledgers")).unwrap();
        let expected = root
            .join("tests/expected")
            .join(path)
            .with_extension("json");
        let file = File::open(&expected).unwrap_or_else(|e| panic!("{}: {e}", expected.display()));
        let pair = serde_json::from_reader(BufReader::new(file)).unwrap();
        compare_case(&pair, &path.display().to_string(), &mut failures);
    }
    assert_eq!(failures, 0, "{failures}/{} ledgers differ", ledgers.len());
}

#[test]
#[ignore = "set SUPERBEAN_BOOKING_PAIRS to the generated JSONL file"]
fn canonical_generated_pairs() {
    let path = std::env::var_os("SUPERBEAN_BOOKING_PAIRS").expect("SUPERBEAN_BOOKING_PAIRS");
    let seed_filter = std::env::var("SUPERBEAN_BOOKING_SEED").ok();
    let mut tested = 0;
    let mut failures = 0;
    let file = BufReader::new(File::open(path).unwrap());
    for (i, line) in file.lines().enumerate() {
        let line = line.unwrap();
        let pair: Value =
            serde_json::from_str(&line).unwrap_or_else(|e| panic!("pair file line {}: {e}", i + 1));
        let seed = pair.get("seed").expect("pair seed").to_string();
        if seed_filter.as_ref().is_some_and(|filter| filter != &seed) {
            continue;
        }
        compare_case(&pair, &format!("seed {seed}"), &mut failures);
        tested += 1;
    }
    assert!(tested > 0, "no generated pairs selected");
    eprintln!("{tested} generated pairs tested");
    assert_eq!(failures, 0, "{failures}/{tested} generated pairs differ");
}

#[test]
fn cost_4_total_price_is_per_original_quantity_before_lot_split() {
    use superbean_types::{Entry, Field, ParsedAmount, PriceSpec};
    let pair: Value = serde_json::from_str(include_str!(
        "../../../tests/expected/booking/GROUP-6-good.json"
    ))
    .unwrap();
    let mut entries = support::parsed(&pair["parse"]["directives"]);
    let Entry::Transaction(tx) = &mut entries.last_mut().unwrap().entry else {
        panic!()
    };
    let Field::Known(ParsedAmount {
        number: Field::Known(n),
        ..
    }) = &tx.postings[0].units
    else {
        panic!()
    };
    let rate = "7".parse::<superbean_types::Decimal>().unwrap();
    tx.postings[0].price = Some(PriceSpec::Total(ParsedAmount {
        number: Field::Known(rate.mul(&n.abs().unwrap()).unwrap()),
        currency: Field::Known("USD".into()),
    }));
    let result = book(&entries, &support::options(&pair["parse"]["options"]));
    let Entry::Transaction(tx) = &result.directives.last().unwrap().entry else {
        panic!()
    };
    assert_eq!(tx.postings.len(), 3);
    for p in &tx.postings[..2] {
        assert!(p.price.as_ref().unwrap().number.exact_eq(&rate));
    }
}

#[test]
fn book_10_matches_both_signs_for_strict_and_limits_fifo_to_opposite_units() {
    for text in [
        include_str!("../../../tests/expected/booking/BOOK-10-good.json"),
        include_str!("../../../tests/expected/booking/BOOK-10-bad.json"),
    ] {
        let pair = serde_json::from_str(text).unwrap();
        assert_eq!(compare(&pair), None);
    }
}

#[test]
fn book_11_drops_zero_units_with_only_cost_missing() {
    for text in [
        include_str!("../../../tests/expected/booking/BOOK-11-good.json"),
        include_str!("../../../tests/expected/booking/BOOK-11-bad.json"),
    ] {
        let pair = serde_json::from_str(text).unwrap();
        assert_eq!(compare(&pair), None);
    }
}
