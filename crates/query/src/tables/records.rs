use super::*;
use std::fmt::Write;

pub(super) fn kind(entry: &Directive) -> &'static str {
    match entry.entry {
        Entry::Open { .. } => "Open",
        Entry::Close { .. } => "Close",
        Entry::Commodity { .. } => "Commodity",
        Entry::Balance { .. } => "Balance",
        Entry::Pad { .. } => "Pad",
        Entry::Note { .. } => "Note",
        Entry::Document { .. } => "Document",
        Entry::Event { .. } => "Event",
        Entry::Price { .. } => "Price",
        Entry::Query { .. } => "Query",
        Entry::Custom { .. } => "Custom",
        Entry::Transaction(_) => "Transaction",
    }
}

fn entry_fields(entry: &Directive) -> Vec<(&'static str, V)> {
    let mut fields = vec![("meta", entry_meta(entry)), ("date", V::Date(entry.date))];
    match &entry.entry {
        Entry::Open {
            account,
            currencies,
            booking,
        } => {
            fields.push(("account", text(account.as_str())));
            fields.push((
                "currencies",
                currencies.as_ref().map_or(V::Null, |currencies| {
                    V::List(currencies.iter().map(|c| text(c.as_str())).collect())
                }),
            ));
            fields.push(("booking", booking.map_or(V::Null, V::Booking)));
        }
        Entry::Close { account } => fields.push(("account", text(account.as_str()))),
        Entry::Commodity { currency } => fields.push(("currency", text(currency.as_str()))),
        Entry::Balance {
            account,
            amount,
            tolerance,
            diff_amount,
        } => {
            fields.push(("account", text(account.as_str())));
            fields.push(("amount", V::Amount(amount.clone())));
            fields.push(("tolerance", tolerance.clone().map_or(V::Null, V::Dec)));
            fields.push((
                "diff_amount",
                diff_amount.clone().map_or(V::Null, V::Amount),
            ));
        }
        Entry::Pad {
            account,
            source_account,
        } => {
            fields.push(("account", text(account.as_str())));
            fields.push(("source_account", text(source_account.as_str())));
        }
        Entry::Note {
            account,
            comment,
            tags,
            links,
        } => {
            fields.push(("account", text(account.as_str())));
            fields.push(("comment", text(comment)));
            fields.push(("tags", V::FrozenSet(tags.clone())));
            fields.push(("links", V::FrozenSet(links.clone())));
        }
        Entry::Document {
            account,
            filename,
            tags,
            links,
        } => {
            fields.push(("account", text(account.as_str())));
            fields.push(("filename", text(filename)));
            fields.push(("tags", V::FrozenSet(tags.clone())));
            fields.push(("links", V::FrozenSet(links.clone())));
        }
        Entry::Event {
            event_type,
            description,
        } => {
            fields.push(("type", text(event_type)));
            fields.push(("description", text(description)));
        }
        Entry::Price { currency, amount } => {
            fields.push(("currency", text(currency.as_str())));
            fields.push(("amount", V::Amount(amount.clone())));
        }
        Entry::Query { name, query_string } => {
            fields.push(("name", text(name)));
            fields.push(("query_string", text(query_string)));
        }
        Entry::Custom {
            custom_type,
            values,
        } => {
            fields.push(("type", text(custom_type)));
            if values.is_empty() {
                fields.push(("values", V::Null));
            }
        }
        Entry::Transaction(tx) => {
            fields.push(("flag", flag(Some(tx.flag))));
            fields.push(("payee", optional_text(tx.payee.as_deref())));
            fields.push(("narration", text(&tx.narration)));
            fields.push(("tags", V::FrozenSet(tx.tags.clone())));
            fields.push(("links", V::FrozenSet(tx.links.clone())));
        }
    }
    fields
}

fn posting_fields(p: &Posting) -> [(&'static str, V); 6] {
    [
        ("account", text(p.account.as_str())),
        ("units", V::Amount(p.units.clone())),
        ("cost", p.cost.clone().map_or(V::Null, V::Cost)),
        ("price", p.price.clone().map_or(V::Null, V::Amount)),
        ("flag", flag(p.flag)),
        ("meta", posting_meta(p)),
    ]
}

fn dtype(arg: &ValueType) -> String {
    match arg.dtype.as_str() {
        "Account" | "AccountDummy" | "<AccountDummy>" => "<AccountDummy>".into(),
        "Amount" => "<class 'beancount.core.amount.Amount'>".into(),
        "Decimal" => "<class 'decimal.Decimal'>".into(),
        "date" => "<class 'datetime.date'>".into(),
        tag @ ("bool" | "str" | "int" | "NoneType" | "float") => format!("<class '{tag}'>"),
        _ => arg.dtype.clone(),
    }
}

fn named_fields(fields: impl IntoIterator<Item = (&'static str, V)>) -> String {
    fields
        .into_iter()
        .map(|(k, v)| format!("{k}={}", render::string(&v, true)))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(in crate::tables) fn id(entry: &Directive) -> String {
    let mut hash = md5::Context::new();
    for (_, v) in entry_fields(entry) {
        hash_field(&mut hash, &v);
    }
    match &entry.entry {
        Entry::Transaction(tx) => {
            hash_sorted(
                &mut hash,
                tx.postings.iter().map(|p| {
                    let mut nested = md5::Context::new();
                    for (_, v) in posting_fields(p) {
                        hash_field(&mut nested, &v);
                    }
                    format!("{:x}", nested.finalize())
                }),
            );
        }
        Entry::Custom { values, .. } if !values.is_empty() => {
            hash_sorted(
                &mut hash,
                values.iter().map(|arg| {
                    let mut nested = md5::Context::new();
                    hash_field(&mut nested, &value(&arg.value));
                    nested.consume(dtype(arg));
                    format!("{:x}", nested.finalize())
                }),
            );
        }
        _ => {}
    }
    format!("{:x}", hash.finalize())
}

fn hash_field(hash: &mut md5::Context, v: &V) {
    match v {
        V::FrozenSet(items) | V::Set(items) => hash_sorted(
            hash,
            items.iter().map(|item| format!("{:x}", md5::compute(item))),
        ),
        V::List(items) => hash_sorted(
            hash,
            items.iter().map(|item| {
                let mut nested = md5::Context::new();
                hash_field(&mut nested, item);
                format!("{:x}", nested.finalize())
            }),
        ),
        _ => hash.consume(render::string(v, matches!(v, V::Bool(_)))),
    }
}

fn hash_sorted(hash: &mut md5::Context, digests: impl Iterator<Item = String>) {
    let mut sorted: Vec<_> = digests.collect();
    sorted.sort_unstable();
    for digest in sorted {
        hash.consume(digest);
    }
}

pub(crate) fn entry_string(entry: &Directive) -> String {
    let mut out = format!("{}({}", kind(entry), named_fields(entry_fields(entry)));
    match &entry.entry {
        Entry::Transaction(tx) => {
            let postings = tx
                .postings
                .iter()
                .map(posting_string)
                .collect::<Vec<_>>()
                .join(", ");
            write!(out, ", postings=[{postings}]").unwrap();
        }
        Entry::Custom { values, .. } if !values.is_empty() => {
            let values = values
                .iter()
                .map(|v| {
                    format!(
                        "ValueType(value={}, dtype={})",
                        render::string(&value(&v.value), true),
                        if v.dtype.contains("Account") {
                            render::repr_text(&dtype(v))
                        } else {
                            dtype(v)
                        },
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            write!(out, ", values=[{values}]").unwrap();
        }
        _ => {}
    }
    out.push(')');
    out
}

pub(crate) fn posting_string(p: &Posting) -> String {
    format!("Posting({})", named_fields(posting_fields(p)))
}
