use super::*;
use std::collections::HashMap;

mod records;

const POSTINGS: &[(&str, &str)] = &[
    ("type", "str"),
    ("id", "str"),
    ("date", "date"),
    ("year", "int"),
    ("month", "int"),
    ("day", "int"),
    ("filename", "str"),
    ("lineno", "int"),
    ("location", "str"),
    ("flag", "str"),
    ("payee", "str"),
    ("narration", "str"),
    ("description", "str"),
    ("tags", "set"),
    ("links", "set"),
    ("posting_flag", "str"),
    ("account", "str"),
    ("other_accounts", "set"),
    ("number", "Decimal"),
    ("currency", "str"),
    ("cost_number", "Decimal"),
    ("cost_currency", "str"),
    ("cost_date", "date"),
    ("cost_label", "str"),
    ("position", "Position"),
    ("price", "Amount"),
    ("weight", "Amount"),
    ("balance", "Inventory"),
    ("meta", "dict"),
    ("entry", "Transaction"),
    ("accounts", "Set"),
];
const ENTRIES: &[(&str, &str)] = &[
    ("id", "str"),
    ("type", "str"),
    ("filename", "str"),
    ("lineno", "int"),
    ("date", "date"),
    ("year", "int"),
    ("month", "int"),
    ("day", "int"),
    ("flag", "str"),
    ("payee", "str"),
    ("narration", "str"),
    ("description", "str"),
    ("tags", "set"),
    ("links", "set"),
    ("meta", "dict"),
    ("accounts", "Set"),
];
const TRANSACTIONS: &[(&str, &str)] = &[
    ("meta", "Metadata"),
    ("date", "date"),
    ("flag", "str"),
    ("payee", "str"),
    ("narration", "str"),
    ("tags", "set"),
    ("links", "set"),
    ("accounts", "Set"),
];
const PRICES: &[(&str, &str)] = &[
    ("meta", "Metadata"),
    ("date", "date"),
    ("currency", "str"),
    ("amount", "Amount"),
];
const BALANCES: &[(&str, &str)] = &[
    ("meta", "Metadata"),
    ("date", "date"),
    ("account", "str"),
    ("amount", "Amount"),
    ("tolerance", "Decimal"),
    ("discrepancy", "Amount"),
];
const NOTES: &[(&str, &str)] = &[
    ("meta", "Metadata"),
    ("date", "date"),
    ("account", "str"),
    ("comment", "str"),
    ("tags", "frozenset"),
    ("links", "frozenset"),
];
const EVENTS: &[(&str, &str)] = &[
    ("meta", "Metadata"),
    ("date", "date"),
    ("type", "str"),
    ("description", "str"),
];
const DOCUMENTS: &[(&str, &str)] = &[
    ("meta", "Metadata"),
    ("date", "date"),
    ("account", "str"),
    ("filename", "str"),
    ("tags", "frozenset"),
    ("links", "frozenset"),
];
const ACCOUNTS: &[(&str, &str)] = &[("account", "str"), ("open", "Open"), ("close", "Close")];
const COMMODITIES: &[(&str, &str)] = &[("meta", "Metadata"), ("date", "date"), ("name", "str")];
const PRINT: &[(&str, &str)] = &[("ROW(*)", "object")];

fn fields(table: &str) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match table {
        "postings" => POSTINGS,
        "entries" => ENTRIES,
        "transactions" => TRANSACTIONS,
        "prices" => PRICES,
        "balances" => BALANCES,
        "notes" => NOTES,
        "events" => EVENTS,
        "documents" => DOCUMENTS,
        "accounts" => ACCOUNTS,
        "commodities" => COMMODITIES,
        "print" => PRINT,
        "" => &[],
        _ => return None,
    })
}

pub(super) fn schema(table: &str) -> Option<Vec<Column>> {
    Some(
        fields(table)?
            .iter()
            .map(|&(name, datatype)| Column {
                name: name.into(),
                datatype: datatype.into(),
            })
            .collect(),
    )
}

pub(super) fn wildcard(table: &str) -> Vec<String> {
    if table == "postings" {
        ["date", "flag", "payee", "narration", "position"]
            .map(String::from)
            .to_vec()
    } else {
        let fields = fields(table).unwrap_or_default();
        let fields =
            if fields.first().is_some_and(|&(name, _)| name == "meta") && table != "commodities" {
                &fields[1..]
            } else {
                fields
            };
        fields.iter().map(|&(name, _)| name.to_owned()).collect()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Row<'a> {
    pub entry: Option<&'a Directive>,
    pub posting: Option<&'a Posting>,
    account: Option<&'a Account>,
    open: Option<&'a Directive>,
    close: Option<&'a Directive>,
    kind: RowKind,
}

#[derive(Clone, Copy, Default)]
enum RowKind {
    #[default]
    Plain,
    Document,
    Event,
    Entries,
    Postings(usize),
}

pub(super) fn rows<'a>(
    table: &str,
    entries: &'a [Directive],
) -> Box<dyn Iterator<Item = Row<'a>> + 'a> {
    match table {
        "" => Box::new(std::iter::once(Row::default())),
        "accounts" => Box::new(account_rows(entries).into_iter()),
        "postings" => Box::new(entries.iter().flat_map(|entry| {
            let postings = match &entry.entry {
                Entry::Transaction(tx) => tx.postings.as_slice(),
                _ => &[],
            };
            postings
                .iter()
                .enumerate()
                .map(move |(index, posting)| Row {
                    entry: Some(entry),
                    posting: Some(posting),
                    kind: RowKind::Postings(index),
                    ..Row::default()
                })
        })),
        "entries" | "print" => Box::new(entries.iter().map(|entry| Row {
            entry: Some(entry),
            kind: RowKind::Entries,
            ..Row::default()
        })),
        _ => {
            let (keep, kind): (fn(&Entry<Posting>) -> bool, RowKind) = match table {
                "transactions" => (|e| matches!(e, Entry::Transaction(_)), RowKind::Plain),
                "prices" => (|e| matches!(e, Entry::Price { .. }), RowKind::Plain),
                "balances" => (|e| matches!(e, Entry::Balance { .. }), RowKind::Plain),
                "notes" => (|e| matches!(e, Entry::Note { .. }), RowKind::Plain),
                "events" => (|e| matches!(e, Entry::Event { .. }), RowKind::Event),
                "documents" => (|e| matches!(e, Entry::Document { .. }), RowKind::Document),
                "commodities" => (|e| matches!(e, Entry::Commodity { .. }), RowKind::Plain),
                _ => return Box::new(std::iter::empty()),
            };
            Box::new(
                entries
                    .iter()
                    .filter(move |entry| keep(&entry.entry))
                    .map(move |entry| Row {
                        entry: Some(entry),
                        kind,
                        ..Row::default()
                    }),
            )
        }
    }
}

fn account_rows(entries: &[Directive]) -> Vec<Row<'_>> {
    let mut rows = Vec::<Row<'_>>::new();
    let mut index = HashMap::new();
    for entry in entries {
        let (account, open) = match &entry.entry {
            Entry::Open { account, .. } => (account, true),
            Entry::Close { account } => (account, false),
            _ => continue,
        };
        let i = *index.entry(account).or_insert_with(|| {
            let i = rows.len();
            rows.push(Row {
                account: Some(account),
                ..Row::default()
            });
            i
        });
        let row = &mut rows[i];
        let field = if open { &mut row.open } else { &mut row.close };
        field.get_or_insert(entry);
    }
    rows
}

impl Row<'_> {
    pub fn get(&self, name: &str) -> Result<V> {
        let Some(entry) = self.entry else {
            return Ok(match name {
                "account" => self.account.map_or(V::Null, |x| text(x.as_str())),
                "open" => self.open.map_or(V::Null, directive),
                "close" => self.close.map_or(V::Null, directive),
                _ => return Err(unknown_column(name)),
            });
        };

        if let (RowKind::Postings(index), Some(posting)) = (self.kind, self.posting) {
            match name {
                "filename" | "lineno" | "location" => {
                    return source_column(posting.source.as_ref(), posting.meta.as_ref(), name);
                }
                "meta" => return Ok(posting_meta(posting)),
                "entry" => return Ok(directive(entry)),
                "posting_flag" => return Ok(flag(posting.flag)),
                "account" => return Ok(text(posting.account.as_str())),
                "other_accounts" => {
                    let Entry::Transaction(tx) = &entry.entry else {
                        unreachable!("a posting row requires a transaction");
                    };
                    let accounts: BTreeSet<_> = tx
                        .postings
                        .iter()
                        .enumerate()
                        .filter(|&(i, _)| i != index)
                        .map(|(_, p)| p.account.as_str())
                        .collect();
                    return Ok(V::List(accounts.into_iter().map(text).collect()));
                }
                "number" => return Ok(V::Dec(posting.units.number.clone())),
                "currency" => return Ok(text(posting.units.currency.as_str())),
                "cost_number" => {
                    return Ok(posting
                        .cost
                        .as_ref()
                        .map_or(V::Null, |c| V::Dec(c.number.clone())));
                }
                "cost_currency" => {
                    return Ok(posting
                        .cost
                        .as_ref()
                        .map_or(V::Null, |c| text(c.currency.as_str())));
                }
                "cost_date" => {
                    return Ok(posting
                        .cost
                        .as_ref()
                        .and_then(|c| c.date)
                        .map_or(V::Null, V::Date));
                }
                "cost_label" => {
                    return Ok(posting
                        .cost
                        .as_ref()
                        .map_or_else(|| text(""), |c| optional_text(c.label.as_deref())));
                }
                "position" => {
                    return Ok(V::Position(Position {
                        units: posting.units.clone(),
                        cost: posting.cost.clone(),
                    }));
                }
                "price" => return Ok(posting.price.clone().map_or(V::Null, V::Amount)),
                "weight" => {
                    return superbean_booking::prices::weight(posting)
                        .map(V::Amount)
                        .map_err(|e| Error::new("EvaluationError", 0, e.to_string()));
                }
                _ => {}
            }
        }

        let (year, month, day) = entry.date.ymd();
        Ok(match name {
            "ROW(*)" | "entry" => directive(entry),
            "id" => V::Str(records::id(entry)),
            "type" if matches!(self.kind, RowKind::Event) => {
                let Entry::Event { event_type, .. } = &entry.entry else {
                    unreachable!()
                };
                text(event_type)
            }
            "type" => text(records::kind(entry).to_ascii_lowercase()),
            "filename" if matches!(self.kind, RowKind::Document) => {
                let Entry::Document { filename, .. } = &entry.entry else {
                    unreachable!()
                };
                text(filename)
            }
            "filename" | "lineno" => {
                return source_column(Some(&entry.source), Some(&entry.meta), name);
            }
            "date" => V::Date(entry.date),
            "year" => V::Int(year.into()),
            "month" => V::Int(month.into()),
            "day" => V::Int(day.into()),
            "accounts" => accounts(entry),
            "meta" => entry_meta(entry),
            "description" if matches!(self.kind, RowKind::Event) => {
                let Entry::Event { description, .. } = &entry.entry else {
                    unreachable!()
                };
                text(description)
            }
            "description" => match &entry.entry {
                Entry::Transaction(tx) => {
                    let payee = tx.payee.as_deref().unwrap_or_default();
                    match (payee.is_empty(), tx.narration.is_empty()) {
                        (false, false) => V::Str(format!("{payee} | {}", tx.narration)),
                        (false, true) => text(payee),
                        _ => text(&tx.narration),
                    }
                }
                _ => V::Null,
            },
            "flag" | "payee" | "narration" | "tags" | "links" => {
                tag_or_transaction(&entry.entry, name)
            }
            "account" => match &entry.entry {
                Entry::Balance { account, .. }
                | Entry::Note { account, .. }
                | Entry::Document { account, .. } => text(account.as_str()),
                _ => return Err(unknown_column(name)),
            },
            "currency" => match &entry.entry {
                Entry::Price { currency, .. } => text(currency.as_str()),
                _ => return Err(unknown_column(name)),
            },
            "name" => match &entry.entry {
                Entry::Commodity { currency } => text(currency.as_str()),
                _ => return Err(unknown_column(name)),
            },
            "amount" => match &entry.entry {
                Entry::Price { amount, .. } | Entry::Balance { amount, .. } => {
                    V::Amount(amount.clone())
                }
                _ => return Err(unknown_column(name)),
            },
            "tolerance" => match &entry.entry {
                Entry::Balance { tolerance, .. } => tolerance.clone().map_or(V::Null, V::Dec),
                _ => return Err(unknown_column(name)),
            },
            "discrepancy" => match &entry.entry {
                Entry::Balance { diff_amount, .. } => {
                    diff_amount.clone().map_or(V::Null, V::Amount)
                }
                _ => return Err(unknown_column(name)),
            },
            "comment" => match &entry.entry {
                Entry::Note { comment, .. } => text(comment),
                _ => return Err(unknown_column(name)),
            },
            _ => return Err(unknown_column(name)),
        })
    }
}

fn unknown_column(name: &str) -> Error {
    Error::new("CompilationError", 0, format!("column {name:?} not found"))
}

fn tag_or_transaction(entry: &Entry<Posting>, name: &str) -> V {
    match (entry, name) {
        (Entry::Transaction(tx), "flag") => flag(Some(tx.flag)),
        (Entry::Transaction(tx), "payee") => optional_text(tx.payee.as_deref()),
        (Entry::Transaction(tx), "narration") => text(&tx.narration),
        (Entry::Transaction(tx), "tags") => V::FrozenSet(tx.tags.clone()),
        (Entry::Transaction(tx), "links") => V::FrozenSet(tx.links.clone()),
        (Entry::Document { tags, .. } | Entry::Note { tags, .. }, "tags") => {
            V::FrozenSet(tags.clone())
        }
        (Entry::Document { links, .. } | Entry::Note { links, .. }, "links") => {
            V::FrozenSet(links.clone())
        }
        _ => V::Null,
    }
}

fn accounts(entry: &Directive) -> V {
    let set = match &entry.entry {
        Entry::Transaction(tx) => tx.postings.iter().map(|p| p.account.to_string()).collect(),
        Entry::Open { account, .. }
        | Entry::Close { account }
        | Entry::Balance { account, .. }
        | Entry::Note { account, .. }
        | Entry::Document { account, .. } => BTreeSet::from([account.to_string()]),
        Entry::Pad {
            account,
            source_account,
        } => BTreeSet::from([account.to_string(), source_account.to_string()]),
        _ => BTreeSet::new(),
    };
    V::Set(set)
}

fn source_column(source: Option<&Source>, metadata: Option<&Metadata>, name: &str) -> Result<V> {
    if source.is_none() && metadata.is_none() {
        return Ok(V::Null);
    }
    let field = |key| {
        metadata?
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| value(v))
    };
    let filename = field("filename").or_else(|| source.map(|s| text(s.filename.as_ref())));
    let line = field("lineno").or_else(|| source.map(|s| V::Int(s.line)));
    let missing = |field| Error::new("KeyError", 0, field);
    match name {
        "filename" => filename.ok_or_else(|| missing("filename")),
        "lineno" => line.ok_or_else(|| missing("lineno")),
        "location" => {
            let file = filename.ok_or_else(|| missing("filename"))?;
            let line = line.ok_or_else(|| missing("lineno"))?;
            Ok(V::Str(format!(
                "{}:{}:",
                render::string(&file, false),
                render::string(&line, false)
            )))
        }
        _ => Err(unknown_column(name)),
    }
}

pub(super) fn attr_type(ty: &str, key: &str) -> Option<&'static str> {
    Some(match (ty, key) {
        ("Amount" | "Cost", "number") => "Decimal",
        ("Amount" | "Cost", "currency") => "str",
        ("Cost", "date") => "date",
        ("Cost", "label") => "str",
        ("Position", "units") => "Amount",
        ("Position" | "Posting", "cost") => "Cost",
        ("Posting", "units" | "price") => "Amount",
        ("Posting", "flag" | "account") => "str",
        ("Open" | "Close" | "Transaction" | "Posting", "meta") => "Metadata",
        ("Open" | "Close" | "Transaction", "date") => "date",
        ("Open" | "Close", "account") => "str",
        ("Open", "currencies") => "list",
        ("Open", "booking") => "Booking",
        ("Transaction", "flag" | "payee" | "narration") => "str",
        ("Transaction", "tags" | "links") => "set",
        ("Transaction", "accounts") => "Set",
        _ => return None,
    })
}

pub(super) fn attr(v: V, key: &str) -> Result<V> {
    let value = match (v, key) {
        (V::Null, _) => V::Null,
        (V::Amount(a), "number") => V::Dec(a.number),
        (V::Amount(a), "currency") => text(a.currency.as_str()),
        (V::Cost(c), "number") => V::Dec(c.number),
        (V::Cost(c), "currency") => text(c.currency.as_str()),
        (V::Cost(c), "date") => c.date.map_or(V::Null, V::Date),
        (V::Cost(c), "label") => c.label.map_or(V::Null, V::Str),
        (V::Position(p), "units") => V::Amount(p.units),
        (V::Position(p), "cost") => p.cost.map_or(V::Null, V::Cost),
        (V::Posting(p), "account") => text(p.account.as_str()),
        (V::Posting(p), "units") => V::Amount(p.units.clone()),
        (V::Posting(p), "cost") => p.cost.clone().map_or(V::Null, V::Cost),
        (V::Posting(p), "price") => p.price.clone().map_or(V::Null, V::Amount),
        (V::Posting(p), "flag") => flag(p.flag),
        (V::Posting(p), "meta") => posting_meta(&p),
        (V::Entry(e), "meta") => entry_meta(&e),
        (V::Entry(e), "date") => V::Date(e.date),
        (V::Entry(e), "accounts") => accounts(&e),
        (V::Entry(e), "flag" | "payee" | "narration" | "tags" | "links") => {
            tag_or_transaction(&e.entry, key)
        }
        (V::Entry(e), key) => match (&e.entry, key) {
            (Entry::Open { account, .. } | Entry::Close { account }, "account") => {
                text(account.as_str())
            }
            (Entry::Open { booking, .. }, "booking") => booking.map_or(V::Null, V::Booking),
            (Entry::Open { currencies, .. }, "currencies") => {
                currencies.as_ref().map_or(V::Null, |list| {
                    V::List(list.iter().map(|c| text(c.as_str())).collect())
                })
            }
            _ => return Err(unknown_attribute(key)),
        },
        _ => return Err(unknown_attribute(key)),
    };
    Ok(value)
}

fn unknown_attribute(key: &str) -> Error {
    Error::new(
        "CompilationError",
        0,
        format!("structured type has no attribute {key:?}"),
    )
}

pub(super) fn entry_meta(entry: &Directive) -> V {
    meta(&entry.meta, &entry.source)
}

pub(super) fn meta(m: &Metadata, s: &Source) -> V {
    metadata(Some(m), Some(s))
}

pub(super) fn posting_meta(p: &Posting) -> V {
    metadata(p.meta.as_ref(), p.source.as_ref())
}

fn metadata(m: Option<&Metadata>, s: Option<&Source>) -> V {
    if m.is_none() && s.is_none() {
        return V::Null;
    }
    let mut fields = Vec::new();
    if let Some(s) = s {
        fields.push(("filename".into(), text(s.filename.as_ref())));
        fields.push(("lineno".into(), V::Int(s.line)));
    }
    if let Some(m) = m {
        for (key, field) in m.iter() {
            if let Some((_, old)) = fields.iter_mut().find(|(k, _)| k == key) {
                *old = value(field);
            } else {
                fields.push((key.to_owned(), value(field)));
            }
        }
    }
    V::OrderedDict(fields)
}

pub(super) fn value(v: &Value) -> V {
    match v {
        Value::String(s) | Value::Tag(s) | Value::Opaque { text: s, .. } => text(s),
        Value::Account(a) => text(a.as_str()),
        Value::Currency(c) => text(c.as_str()),
        Value::Number(n) => V::Dec(n.clone()),
        Value::Amount(a) => V::Amount(a.clone()),
        Value::Date(d) => V::Date(*d),
        Value::Bool(b) => V::Bool(*b),
        Value::Null => V::Null,
        Value::List(xs) => V::List(xs.iter().map(value).collect()),
        Value::Tuple(xs) => V::Tuple(xs.iter().map(value).collect()),
        Value::Dict(m) => metadata(Some(m), None),
    }
}

fn text(s: impl Into<String>) -> V {
    V::Str(s.into())
}
fn optional_text(s: Option<&str>) -> V {
    s.map_or(V::Null, text)
}
fn flag(c: Option<char>) -> V {
    c.map_or(V::Null, |x| V::Str(x.to_string()))
}
fn directive(e: &Directive) -> V {
    V::Entry(Arc::new(e.clone()))
}

pub(super) use records::{entry_string, posting_string};
