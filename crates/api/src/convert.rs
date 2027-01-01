use super::*;
use superbean_types as t;

impl From<&t::Amount> for Amount {
    fn from(a: &t::Amount) -> Self {
        Self {
            number: a.number.to_string(),
            currency: a.currency.to_string(),
        }
    }
}
impl From<&t::Cost> for Cost {
    fn from(c: &t::Cost) -> Self {
        Self {
            number: c.number.to_string(),
            currency: c.currency.to_string(),
            date: c.date.map(|d| d.to_string()),
            label: c.label.clone(),
        }
    }
}
fn lots(i: &t::Inventory) -> Vec<Lot> {
    i.iter().map(Lot::from).collect()
}
impl From<&t::Position> for Lot {
    fn from(p: &t::Position) -> Self {
        Self {
            units: (&p.units).into(),
            cost: p.cost.as_ref().map(Into::into),
        }
    }
}
impl From<&t::Value> for MetaValue {
    fn from(v: &t::Value) -> Self {
        use t::Value as M;
        match v {
            M::String(s) => Self::Text { value: s.clone() },
            M::Account(a) => Self::Account {
                value: a.to_string(),
            },
            M::Currency(c) => Self::Currency {
                value: c.to_string(),
            },
            M::Number(n) => Self::Number {
                value: n.to_string(),
            },
            M::Amount(a) => Self::Amount { value: a.into() },
            M::Date(d) => Self::Date {
                value: d.to_string(),
            },
            M::Tag(s) => Self::Tag { value: s.clone() },
            M::Bool(b) => Self::Bool { value: *b },
            M::Null => Self::Null,
            M::List(v) => Self::Sequence {
                items: v.iter().map(Into::into).collect(),
            },
            M::Tuple(v) => Self::Tuple {
                items: v.iter().map(Into::into).collect(),
            },
            M::Dict(m) => Self::Dict { items: metadata(m) },
            M::Opaque { text, .. } => Self::Object { text: text.clone() },
        }
    }
}
pub(super) fn metadata(m: &t::Metadata) -> Vec<MetadataItem> {
    m.iter()
        .map(|(k, v)| MetadataItem {
            key: k.into(),
            value: v.into(),
        })
        .collect()
}
fn strings<'a, T: ToString + 'a>(items: impl IntoIterator<Item = &'a T>) -> Vec<String> {
    items.into_iter().map(ToString::to_string).collect()
}
impl From<&t::Posting> for Posting {
    fn from(p: &t::Posting) -> Self {
        Self {
            account: p.account.to_string(),
            amount: (&p.units).into(),
            cost: p.cost.as_ref().map(Into::into),
            price: p.price.as_ref().map(Into::into),
            flag: p.flag.map(|f| f.to_string()),
            metadata: p.meta.as_ref().map(metadata),
        }
    }
}
impl From<&t::Entry<t::Posting>> for Kind {
    fn from(e: &t::Entry<t::Posting>) -> Self {
        kind(e, false, |tx| Self::Transaction {
            transaction: Transaction {
                flag: tx.flag.to_string(),
                payee: tx.payee.clone(),
                narration: tx.narration.clone(),
                tags: strings(&tx.tags),
                links: strings(&tx.links),
                postings: tx.postings.iter().map(Into::into).collect(),
            },
        })
    }
}
pub(super) fn kind<P>(
    e: &t::Entry<P>,
    parsed: bool,
    transaction: impl FnOnce(&t::TransactionData<P>) -> Kind,
) -> Kind {
    use Kind as K;
    match e {
        Entry::Open {
            account,
            currencies,
            booking,
        } => K::Open {
            account: account.to_string(),
            currencies: currencies.as_ref().map(strings),
            booking: booking.map(Into::into),
        },
        Entry::Close { account } => K::Close {
            account: account.to_string(),
        },
        Entry::Commodity { currency } => K::Commodity {
            currency: currency.to_string(),
        },
        Entry::Balance {
            account,
            amount,
            tolerance,
            diff_amount,
        } => K::Balance {
            account: account.to_string(),
            amount: amount.into(),
            tolerance: tolerance.as_ref().map(ToString::to_string),
            diff_amount: diff_amount.as_ref().map(Into::into),
        },
        Entry::Pad {
            account,
            source_account,
        } => K::Pad {
            account: account.to_string(),
            source_account: source_account.to_string(),
        },
        Entry::Note {
            account,
            comment,
            tags,
            links,
        } => K::Note {
            account: account.to_string(),
            comment: comment.clone(),
            tags: strings(tags),
            links: strings(links),
        },
        Entry::Document {
            account,
            filename,
            tags,
            links,
        } => K::Document {
            account: account.to_string(),
            filename: if parsed {
                filename.clone()
            } else {
                disk::native(filename)
            },
            tags: strings(tags),
            links: strings(links),
        },
        Entry::Event {
            event_type,
            description,
        } => K::Event {
            event_type: event_type.clone(),
            description: description.clone(),
        },
        Entry::Price { currency, amount } => K::Price {
            currency: currency.to_string(),
            amount: amount.into(),
        },
        Entry::Query { name, query_string } => K::Query {
            name: name.clone(),
            query_string: query_string.clone(),
        },
        Entry::Custom {
            custom_type,
            values,
        } => K::Custom {
            custom_type: custom_type.clone(),
            values: values
                .iter()
                .map(|v| Argument {
                    dtype: v.dtype.clone(),
                    value: (&v.value).into(),
                })
                .collect(),
        },
        Entry::Transaction(tx) => transaction(tx),
    }
}
impl From<&t::Precision> for Precision {
    fn from(p: &t::Precision) -> Self {
        Self {
            has_sign: p.has_sign,
            integer_max: p.integer_max,
            fractional_dist: p.fractional_dist.iter().map(|(&k, &v)| (k, v)).collect(),
        }
    }
}
impl From<&t::Options> for Options {
    fn from(o: &t::Options) -> Self {
        Self {
            title: o.title.clone(),
            operating_currency: strings(&o.operating_currency),
            render_commas: o.render_commas,
            name_assets: o.name_assets.clone(),
            name_liabilities: o.name_liabilities.clone(),
            name_equity: o.name_equity.clone(),
            name_income: o.name_income.clone(),
            name_expenses: o.name_expenses.clone(),
            account_previous_balances: o.account_previous_balances.clone(),
            account_previous_earnings: o.account_previous_earnings.clone(),
            account_previous_conversions: o.account_previous_conversions.clone(),
            account_current_earnings: o.account_current_earnings.clone(),
            account_current_conversions: o.account_current_conversions.clone(),
            account_unrealized_gains: o.account_unrealized_gains.clone(),
            account_rounding: o.account_rounding.clone(),
            conversion_currency: o.conversion_currency.to_string(),
            display_precision: o
                .display_precision
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            inferred_tolerance_default: o
                .inferred_tolerance_default
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            tolerance_multiplier: o.tolerance_multiplier.to_string(),
            inferred_tolerance_multiplier: o.inferred_tolerance_multiplier.to_string(),
            infer_tolerance_from_cost: o.infer_tolerance_from_cost,
            documents: o.documents.iter().map(|s| disk::native(s)).collect(),
            plugin_processing_mode: match o.plugin_processing_mode {
                t::ProcessingMode::Default => ProcessingMode::Default,
                t::ProcessingMode::Raw => ProcessingMode::Raw,
            },
            insert_pythonpath: o.insert_pythonpath,
            booking_method: o.booking_method.into(),
            long_string_maxlines: o.long_string_maxlines,
            use_precise_interpolation: o.use_precise_interpolation,
            allow_pipe_separator: o.allow_pipe_separator,
            allow_deprecated_none_for_tags_and_links: o.allow_deprecated_none_for_tags_and_links,
            filename: o.filename.as_deref().map(disk::native),
            include: o.include.iter().map(|s| disk::native(s)).collect(),
            commodities: strings(&o.commodities),
            dcontext: DisplayContext {
                currencies: o
                    .dcontext
                    .currencies
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.into()))
                    .collect(),
                default_precision: (&o.dcontext.default).into(),
                commas: o.dcontext.commas,
            },
            input_hash: o.input_hash.clone(),
            plugin: o
                .plugin
                .iter()
                .map(|(m, c)| Plugin {
                    module: m.clone(),
                    config: c.clone(),
                })
                .collect(),
        }
    }
}
impl From<Booking> for t::Booking {
    fn from(v: Booking) -> Self {
        match v {
            Booking::Strict => Self::Strict,
            Booking::StrictWithSize => Self::StrictWithSize,
            Booking::Fifo => Self::Fifo,
            Booking::Lifo => Self::Lifo,
            Booking::Hifo => Self::Hifo,
            Booking::None => Self::None,
            Booking::Average => Self::Average,
        }
    }
}
impl From<t::Booking> for Booking {
    fn from(v: t::Booking) -> Self {
        match v {
            t::Booking::Strict => Self::Strict,
            t::Booking::StrictWithSize => Self::StrictWithSize,
            t::Booking::Fifo => Self::Fifo,
            t::Booking::Lifo => Self::Lifo,
            t::Booking::Hifo => Self::Hifo,
            t::Booking::None => Self::None,
            t::Booking::Average => Self::Average,
        }
    }
}
pub(super) fn cell(v: &V) -> Cell {
    let pair = |(k, v): (&String, &V)| Pair {
        key: k.clone(),
        value: cell(v),
    };
    match v {
        V::Null => Cell::Null,
        V::Str(s) => Cell::Text { value: s.clone() },
        V::Bool(b) => Cell::Bool { value: *b },
        V::Int(i) => Cell::Integer {
            value: i.to_string(),
        },
        V::BigInt(i) => Cell::Integer {
            value: i.to_string(),
        },
        V::Dec(n) => Cell::Number {
            value: n.to_string(),
        },
        V::Date(d) => Cell::Date {
            value: d.to_string(),
        },
        V::Amount(a) => Cell::Amount { value: a.into() },
        V::Position(p) => Cell::Position { value: p.into() },
        V::Inventory(i) => Cell::Inventory { lots: lots(i) },
        V::Set(s) | V::FrozenSet(s) => Cell::Set { items: strings(s) },
        V::Dict(d) => Cell::Dict {
            items: d.iter().map(pair).collect(),
        },
        V::OrderedDict(d) => Cell::Dict {
            items: d.iter().map(|(k, v)| pair((k, v))).collect(),
        },
        V::List(l) | V::Tuple(l) => Cell::Sequence {
            items: l.iter().map(cell).collect(),
        },
        V::Cost(_) | V::Interval(..) => Cell::Object { text: v.display() },
        V::Entry(_) | V::Posting(_) | V::Booking(_) => Cell::Object {
            text: format!("{v:?}"),
        },
    }
}
