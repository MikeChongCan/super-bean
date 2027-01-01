use super::Output;
use superbean_types::*;

use std::collections::{BTreeMap, BTreeSet};

fn quoted(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::from(quote);
    for c in s.chars() {
        match c {
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c == quote || c == '\\' => {
                result.push('\\');
                result.push(c);
            }
            c if c.is_ascii_control() => result.push_str(&format!("\\x{:02x}", u32::from(c))),
            _ => result.push(c),
        }
    }
    result.push(quote);
    result
}

fn optional<T>(value: Option<T>, display: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| "None".into(), display)
}

fn date(value: Date) -> String {
    let (y, m, d) = value.ymd();
    format!("datetime.date({y}, {m}, {d})")
}

fn number(value: &Decimal) -> String {
    format!("Decimal('{value}')")
}

fn amount(value: &Amount) -> String {
    format!("{} {}", value.number, value.currency)
}

fn cost(value: &Cost) -> String {
    format!(
        "Cost(number={}, currency={}, date={}, label={})",
        number(&value.number),
        quoted(value.currency.as_str()),
        optional(value.date, date),
        optional(value.label.as_deref(), quoted)
    )
}

fn value(item: &Value) -> String {
    match item {
        Value::String(s) | Value::Tag(s) => quoted(s),
        Value::Account(account) => quoted(account.as_str()),
        Value::Currency(currency) => quoted(currency.as_str()),
        Value::Number(n) => number(n),
        Value::Date(d) => date(*d),
        Value::Amount(a) => amount(a),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        Value::List(items) => list(items.iter().map(value), false),
        Value::Tuple(items) => {
            let values = items.iter().map(value).collect::<Vec<_>>().join(", ");
            let comma = if items.len() == 1 { "," } else { "" };
            format!("({values}{comma})")
        }
        Value::Dict(fields) => metadata(None, Some(fields)),
        Value::Opaque { text, .. } => text.clone(),
    }
}

fn metadata(source: Option<&Source>, fields: Option<&Metadata>) -> String {
    let mut values = Vec::new();
    if let Some(source) = source {
        values.push(format!("'filename': {}", quoted(&source.filename)));
        values.push(format!("'lineno': {}", source.line));
    }
    if let Some(fields) = fields {
        values.extend(
            fields
                .iter()
                .map(|(key, field)| format!("{}: {}", quoted(key), value(field))),
        );
    }
    format!("{{{}}}", values.join(", "))
}

fn list(items: impl Iterator<Item = String>, canonical: bool) -> String {
    let mut values: Vec<_> = items.collect();
    if canonical {
        values.sort_unstable();
    }
    format!("[{}]", values.join(", "))
}

fn frozenset(items: &BTreeSet<String>) -> String {
    if items.is_empty() {
        "frozenset()".into()
    } else {
        let tags = items.iter().map(|tag| quoted(tag)).collect::<Vec<_>>();
        format!("frozenset({{{}}})", tags.join(", "))
    }
}

fn booking(method: Booking) -> String {
    let name = match method {
        Booking::Strict => "STRICT",
        Booking::StrictWithSize => "STRICT_WITH_SIZE",
        Booking::Fifo => "FIFO",
        Booking::Lifo => "LIFO",
        Booking::Hifo => "HIFO",
        Booking::None => "NONE",
        Booking::Average => "AVERAGE",
    };
    format!("<Booking.{name}: '{name}'>")
}

fn posting(item: &Posting, canonical: bool) -> String {
    let flag = optional(item.flag, |c| quoted(&c.to_string()));
    let meta = if canonical || (item.source.is_none() && item.meta.is_none()) {
        "None".into()
    } else {
        metadata(item.source.as_ref(), item.meta.as_ref())
    };
    format!(
        "Posting(account={}, units={}, cost={}, price={}, flag={}, meta={meta})",
        quoted(item.account.as_str()),
        amount(&item.units),
        optional(item.cost.as_ref(), cost),
        optional(item.price.as_ref(), amount),
        flag
    )
}

fn entry_repr(d: &Directive, canonical: bool) -> String {
    let (kind, fields) = match &d.entry {
        Entry::Open {
            account,
            currencies,
            booking: method,
        } => (
            "Open",
            format!(
                "account={}, currencies={}, booking={}",
                quoted(account.as_str()),
                optional(currencies.as_ref(), |items| list(
                    items.iter().map(|c| quoted(c.as_str())),
                    canonical
                )),
                optional(*method, booking),
            ),
        ),
        Entry::Close { account } => ("Close", format!("account={}", quoted(account.as_str()))),
        Entry::Commodity { currency } => (
            "Commodity",
            format!("currency={}", quoted(currency.as_str())),
        ),
        Entry::Balance {
            account,
            amount: units,
            tolerance,
            diff_amount,
        } => (
            "Balance",
            format!(
                "account={}, amount={}, tolerance={}, diff_amount={}",
                quoted(account.as_str()),
                amount(units),
                optional(tolerance.as_ref(), number),
                optional(diff_amount.as_ref(), amount),
            ),
        ),
        Entry::Pad {
            account,
            source_account,
        } => (
            "Pad",
            format!(
                "account={}, source_account={}",
                quoted(account.as_str()),
                quoted(source_account.as_str())
            ),
        ),
        Entry::Note {
            account,
            comment,
            tags,
            links,
        } => (
            "Note",
            format!(
                "account={}, comment={}, tags={}, links={}",
                quoted(account.as_str()),
                quoted(comment),
                frozenset(tags),
                frozenset(links),
            ),
        ),
        Entry::Document {
            account,
            filename,
            tags,
            links,
        } => (
            "Document",
            format!(
                "account={}, filename={}, tags={}, links={}",
                quoted(account.as_str()),
                quoted(filename),
                frozenset(tags),
                frozenset(links),
            ),
        ),
        Entry::Event {
            event_type,
            description,
        } => (
            "Event",
            format!(
                "type={}, description={}",
                quoted(event_type),
                quoted(description)
            ),
        ),
        Entry::Price {
            currency,
            amount: units,
        } => (
            "Price",
            format!(
                "currency={}, amount={}",
                quoted(currency.as_str()),
                amount(units)
            ),
        ),
        Entry::Query { name, query_string } => (
            "Query",
            format!(
                "name={}, query_string={}",
                quoted(name),
                quoted(query_string)
            ),
        ),
        Entry::Custom {
            custom_type,
            values,
        } => (
            "Custom",
            format!(
                "type={}, values={}",
                quoted(custom_type),
                list(
                    values.iter().map(|item| format!(
                        "ValueType(value={}, dtype=<class {}>)",
                        value(&item.value),
                        quoted(&item.dtype)
                    )),
                    canonical
                )
            ),
        ),
        Entry::Transaction(tx) => (
            "Transaction",
            format!(
                "flag={}, payee={}, narration={}, tags={}, links={}, postings={}",
                quoted(&tx.flag.to_string()),
                optional(tx.payee.as_deref(), quoted),
                quoted(&tx.narration),
                frozenset(&tx.tags),
                frozenset(&tx.links),
                list(tx.postings.iter().map(|p| posting(p, canonical)), canonical)
            ),
        ),
    };
    let meta = if canonical {
        String::new()
    } else {
        format!("meta={}, ", metadata(Some(&d.source), Some(&d.meta)))
    };
    format!("{kind}({meta}date={}, {fields})", date(d.date))
}

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("noduplicates takes no configuration".into());
    }

    let mut seen = BTreeMap::new();
    let mut errors = Vec::new();
    for directive in &entries {
        if !matches!(directive.entry, Entry::Price { .. })
            && let Some(previous) = seen.insert(entry_repr(directive, true), directive)
        {
            errors.push(Diagnostic {
                code: ErrorCode::PluginCheck,
                plugin_class: Some("CompareError".into()),
                severity: Severity::Error,
                source: directive.source.clone(),
                message: format!(
                    "Duplicate entry: {} == {}",
                    entry_repr(directive, false),
                    entry_repr(previous, false)
                ),
                entry: Some(RelatedEntry::Booked(Box::new(directive.clone()))),
            });
        }
    }
    Ok((entries, errors))
}

#[test]
fn plug_13_noduplicates_matches_baseline_class_and_line() {
    let good = include_bytes!("../../../../tests/ledgers/plugins/PLUG-13-good.bean");
    let bad = include_bytes!("../../../../tests/ledgers/plugins/PLUG-13-bad.bean");
    super::shared::check_scenarios(run, good, bad, &[("CompareError", 7)]);
}
