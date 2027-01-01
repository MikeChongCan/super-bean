use super::*;

pub(super) fn print(rows: &[Vec<V>], context: &DisplayContext) -> String {
    let mut printer = Printer {
        context: DisplayContext {
            commas: context.commas,
            ..DisplayContext::default()
        },
        out: String::new(),
    };
    let mut last = None;
    for row in rows {
        let [V::Entry(entry)] = row.as_slice() else {
            continue;
        };
        let kind = std::mem::discriminant(&entry.entry);
        if matches!(entry.entry, Entry::Transaction(_) | Entry::Commodity { .. })
            || last.is_some_and(|last| last != kind)
        {
            printer.out.push('\n');
        }
        printer.entry(entry);
        last = Some(kind);
    }
    printer.out
}

struct Printer {
    context: DisplayContext,
    out: String,
}

impl Printer {
    fn number(&self, n: &Decimal, currency: &Currency) -> String {
        superbean_syntax::display_number(n, currency, &self.context)
            .unwrap_or_else(|_| n.to_string())
    }

    fn amount(&self, a: &Amount) -> String {
        format!("{} {}", self.number(&a.number, &a.currency), a.currency)
    }

    fn entry(&mut self, directive: &Directive) {
        write!(self.out, "{} ", directive.date).unwrap();
        match &directive.entry {
            Entry::Open {
                account,
                currencies,
                booking,
            } => {
                write!(self.out, "open {account}").unwrap();
                let list = currencies
                    .iter()
                    .flatten()
                    .map(Currency::as_str)
                    .collect::<Vec<_>>()
                    .join(",");
                if !list.is_empty() || booking.is_some() {
                    spaces(
                        &mut self.out,
                        48usize.saturating_sub(width(account.as_str())).max(1),
                    );
                    self.out.push_str(&list);
                    if let Some(booking) = booking {
                        write!(self.out, " \"{}\"", booking_name(*booking)).unwrap();
                    }
                }
            }
            Entry::Close { account } => write!(self.out, "close {account}").unwrap(),
            Entry::Commodity { currency } => write!(self.out, "commodity {currency}").unwrap(),
            Entry::Balance {
                account,
                amount,
                tolerance,
                diff_amount,
            } => {
                let number = self.number(&amount.number, &amount.currency);
                write!(
                    self.out,
                    "balance {account:<47} {number}",
                    account = account.as_str()
                )
                .unwrap();
                if let Some(tolerance) = tolerance {
                    write!(self.out, " ~ {tolerance}").unwrap();
                }
                write!(self.out, " {}", amount.currency).unwrap();
                if let Some(diff) = diff_amount {
                    let formatted = self.amount(diff);
                    write!(self.out, "   ; Diff: {formatted}").unwrap();
                }
            }
            Entry::Pad {
                account,
                source_account,
            } => write!(self.out, "pad {account} {source_account}").unwrap(),
            Entry::Note {
                account,
                comment,
                tags,
                links,
            } => {
                write!(self.out, "note {account} \"{comment}\"").unwrap();
                self.suffix(tags, links);
            }
            Entry::Document {
                account,
                filename,
                tags,
                links,
            } => {
                write!(self.out, "document {account} \"{filename}\"").unwrap();
                self.suffix(tags, links);
            }
            Entry::Event {
                event_type,
                description,
            } => {
                write!(self.out, "event \"{event_type}\" \"{description}\"").unwrap();
            }
            Entry::Price { currency, amount } => {
                let shown = self.number(&amount.number, &amount.currency);
                write!(self.out, "price {currency}").unwrap();
                let pad = 41usize
                    .saturating_sub(width(currency.as_str()) + width(&shown))
                    .max(1);
                spaces(&mut self.out, pad);
                write!(self.out, "{shown} {}", amount.currency).unwrap();
            }
            Entry::Query { name, query_string } => {
                write!(self.out, "query \"{name}\" \"{query_string}\"").unwrap();
            }
            Entry::Custom {
                custom_type,
                values,
            } => {
                write!(self.out, "custom \"{custom_type}\"").unwrap();
                for argument in values {
                    let formatted = match &argument.value {
                        Value::String(a) if argument.dtype.contains("Account") => a.clone(),
                        Value::Account(a) => a.to_string(),
                        value => self.value(value),
                    };
                    write!(self.out, " {formatted}").unwrap();
                }
            }
            Entry::Transaction(tx) => {
                self.transaction(tx, &directive.meta);
                return;
            }
        }
        self.out.push('\n');
        self.metadata(&directive.meta, "  ");
    }

    fn transaction(&mut self, tx: &Transaction, metadata: &Metadata) {
        write!(self.out, "{}", tx.flag).unwrap();
        if let Some(payee) = tx.payee.as_deref().filter(|p| !p.is_empty()) {
            write!(self.out, " {} {}", quote(payee), quote(&tx.narration)).unwrap();
        } else if !tx.narration.is_empty() {
            write!(self.out, " {}", quote(&tx.narration)).unwrap();
        } else if tx.tags.is_empty() && tx.links.is_empty() {
            self.out.push(' ');
        }
        self.suffix(&tx.tags, &tx.links);
        self.out.push('\n');
        self.metadata(metadata, "  ");

        let postings: Vec<_> = tx
            .postings
            .iter()
            .map(|posting| {
                let account = posting.flag.map_or_else(
                    || posting.account.to_string(),
                    |flag| format!("{flag} {}", posting.account),
                );
                let number = self.number(&posting.units.number, &posting.units.currency);
                (posting, account, number)
            })
            .collect();
        let account_width = postings
            .iter()
            .map(|(_, account, _)| width(account))
            .max()
            .unwrap_or(0);
        let number_width = postings
            .iter()
            .map(|(_, _, number)| width(number))
            .max()
            .unwrap_or(0);
        for (p, account, n) in postings {
            write!(
                self.out,
                "  {account:<account_width$}  {n:>number_width$} {}",
                p.units.currency
            )
            .unwrap();
            if let Some(cost) = &p.cost {
                let number = self.number(&cost.number, &cost.currency);
                write!(self.out, " {{{number} {}", cost.currency).unwrap();
                if let Some(date) = cost.date {
                    write!(self.out, ", {date}").unwrap();
                }
                if let Some(label) = cost.label.as_deref().filter(|s| !s.is_empty()) {
                    write!(self.out, ", \"{label}\"").unwrap();
                }
                self.out.push('}');
            }
            if let Some(price) = &p.price {
                let formatted = self.amount(price);
                write!(self.out, " @ {formatted}").unwrap();
            }
            self.out.push('\n');
            if let Some(metadata) = &p.meta {
                self.metadata(metadata, "    ");
            }
        }
    }

    fn metadata(&mut self, meta: &Metadata, indent: &str) {
        for (key, value) in meta.iter() {
            if matches!(key, "filename" | "lineno")
                || key.starts_with("__")
                || matches!(value, Value::Dict(_))
            {
                continue;
            }
            let shown = self.value(value);
            writeln!(self.out, "{indent}{key}: {shown}").unwrap();
        }
    }

    fn value(&self, val: &Value) -> String {
        match val {
            Value::String(s) | Value::Tag(s) => quote(s),
            Value::Account(a) => quote(a.as_str()),
            Value::Currency(c) => quote(c.as_str()),
            Value::Number(n) => n.to_string(),
            Value::Amount(a) => self.amount(a),
            Value::Date(d) => d.to_string(),
            Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Value::Null => String::new(),
            _ => string(&tables::value(val), false),
        }
    }

    fn suffix(&mut self, tags: &BTreeSet<String>, links: &BTreeSet<String>) {
        for tag in tags {
            write!(self.out, " #{tag}").unwrap();
        }
        for link in links {
            write!(self.out, " ^{link}").unwrap();
        }
    }
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}
