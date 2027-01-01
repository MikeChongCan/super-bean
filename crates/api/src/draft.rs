use super::*;
use superbean_types::{
    self as t,
    Field::{Known, Missing},
};
const SPAN: t::Span = t::Span { start: 0, end: 0 };
fn number(n: String) -> Result<t::Decimal, Error> {
    n.parse().map_err(|_| Error::Print)
}
fn flag(s: String) -> Result<char, Error> {
    let mut chars = s.chars();
    let f = chars.next().ok_or(Error::Print)?;
    if chars.next().is_some() {
        return Err(Error::Print);
    }
    Ok(f)
}
fn amount(a: Amount) -> Result<t::Amount, Error> {
    Ok(t::Amount {
        number: number(a.number)?,
        currency: a.currency.into(),
    })
}
fn units(a: Amount) -> Result<t::ParsedAmount, Error> {
    let a = amount(a)?;
    Ok(t::ParsedAmount {
        number: Known(a.number),
        currency: Known(a.currency),
    })
}
fn cost(c: Cost) -> Result<t::CostSpec, Error> {
    Ok(t::CostSpec {
        number_per: Known(number(c.number)?),
        number_total: None,
        currency: Known(c.currency.into()),
        date: c.date.as_deref().map(date).transpose()?,
        label: c.label,
        merge: false,
    })
}
fn value(v: MetaValue) -> Result<t::Value, Error> {
    use t::Value as M;
    Ok(match v {
        MetaValue::Null => M::Null,
        MetaValue::Text { value } => M::String(value),
        MetaValue::Account { value } => M::Account(value.into()),
        MetaValue::Currency { value } => M::Currency(value.into()),
        MetaValue::Number { value } => M::Number(number(value)?),
        MetaValue::Amount { value } => M::Amount(amount(value)?),
        MetaValue::Date { value } => M::Date(date(&value)?),
        MetaValue::Tag { value } => M::Tag(value),
        MetaValue::Bool { value } => M::Bool(value),
        _ => return Err(Error::Print),
    })
}
fn meta(items: Vec<MetadataItem>) -> Result<t::Metadata, Error> {
    items
        .into_iter()
        .map(|i| Ok((i.key, value(i.value)?)))
        .collect::<Result<Vec<_>, Error>>()?
        .try_into()
        .map_err(|_| Error::Print)
}
fn posting(p: Posting) -> Result<t::ParsedPosting, Error> {
    let mut items = p.metadata.unwrap_or_default();
    remove_internal_metadata(&mut items);
    Ok(t::ParsedPosting {
        account: p.account.into(),
        units: Known(units(p.amount)?),
        cost: p.cost.map(cost).transpose()?,
        price: p.price.map(units).transpose()?.map(t::PriceSpec::Unit),
        flag: p.flag.map(flag).transpose()?,
        meta: Some(meta(items)?),
        source: None,
        span: SPAN,
    })
}
fn optional<T>(value: Option<T>) -> t::Field<T> {
    value.map_or(Missing, Known)
}
fn partial_amount(value: PartialAmount) -> Result<t::ParsedAmount, Error> {
    Ok(t::ParsedAmount {
        number: optional(value.number.map(number).transpose()?),
        currency: optional(value.currency.map(Into::into)),
    })
}
fn parsed_posting(p: ParsedPosting) -> Result<t::ParsedPosting, Error> {
    Ok(t::ParsedPosting {
        account: p.account.into(),
        units: optional(p.amount.map(partial_amount).transpose()?),
        cost: p
            .cost
            .map(|c| -> Result<_, Error> {
                Ok(t::CostSpec {
                    number_per: optional(c.per.map(number).transpose()?),
                    number_total: c
                        .total
                        .map(|total| match total {
                            TotalCost::Missing => Ok::<_, Error>(Missing),
                            TotalCost::Number { number: n } => Ok(Known(number(n)?)),
                        })
                        .transpose()?,
                    currency: optional(c.currency.map(Into::into)),
                    date: c.date.as_deref().map(date).transpose()?,
                    label: c.label,
                    merge: c.merge,
                })
            })
            .transpose()?,
        price: p
            .price
            .map(|p| -> Result<_, Error> {
                let amount = partial_amount(p.amount)?;
                Ok(if p.total {
                    t::PriceSpec::Total(amount)
                } else {
                    t::PriceSpec::Unit(amount)
                })
            })
            .transpose()?,
        flag: p.flag.map(flag).transpose()?,
        meta: Some(meta(p.metadata.unwrap_or_default())?),
        source: None,
        span: SPAN,
    })
}
fn field<T: ToString>(value: &t::Field<T>) -> Option<String> {
    match value {
        Known(value) => Some(value.to_string()),
        Missing => None,
    }
}
fn from_partial(a: &t::ParsedAmount) -> PartialAmount {
    PartialAmount {
        number: field(&a.number),
        currency: field(&a.currency),
    }
}
pub(super) fn from_posting(p: &t::ParsedPosting) -> ParsedPosting {
    ParsedPosting {
        account: p.account.to_string(),
        amount: match &p.units {
            Missing => None,
            Known(a) => Some(from_partial(a)),
        },
        cost: p.cost.as_ref().map(|c| ParsedCost {
            per: field(&c.number_per),
            total: c.number_total.as_ref().map(|n| match n {
                Known(n) => TotalCost::Number {
                    number: n.to_string(),
                },
                Missing => TotalCost::Missing,
            }),
            currency: field(&c.currency),
            date: c.date.map(|d| d.to_string()),
            label: c.label.clone(),
            merge: c.merge,
        }),
        price: p.price.as_ref().map(|p| match p {
            t::PriceSpec::Unit(a) => ParsedPrice {
                amount: from_partial(a),
                total: false,
            },
            t::PriceSpec::Total(a) => ParsedPrice {
                amount: from_partial(a),
                total: true,
            },
        }),
        flag: p.flag.map(|f| f.to_string()),
        metadata: p.meta.as_ref().map(convert::metadata),
    }
}
fn from_source(d: &t::ParsedDirective) -> Draft {
    Draft {
        date: d.date.to_string(),
        metadata: convert::metadata(&d.meta),
        kind: convert::kind(&d.entry, true, |tx| Kind::ParsedTransaction {
            transaction: ParsedTransaction {
                flag: tx.flag.to_string(),
                payee: tx.payee.clone(),
                narration: tx.narration.clone(),
                tags: tx.tags.iter().cloned().collect(),
                links: tx.links.iter().cloned().collect(),
                postings: tx.postings.iter().map(from_posting).collect(),
            },
        }),
    }
}
fn body(k: Kind) -> Result<t::Entry<t::ParsedPosting>, Error> {
    Ok(match k {
        Kind::Open {
            account,
            currencies,
            booking,
        } => Entry::Open {
            account: account.into(),
            currencies: currencies.map(|v| v.into_iter().map(Into::into).collect()),
            booking: booking.map(Into::into),
        },
        Kind::Close { account } => Entry::Close {
            account: account.into(),
        },
        Kind::Commodity { currency } => Entry::Commodity {
            currency: currency.into(),
        },
        Kind::Balance {
            account,
            amount: a,
            tolerance,
            ..
        } => Entry::Balance {
            account: account.into(),
            amount: amount(a)?,
            tolerance: tolerance.map(number).transpose()?,
            diff_amount: None,
        },
        Kind::Pad {
            account,
            source_account,
        } => Entry::Pad {
            account: account.into(),
            source_account: source_account.into(),
        },
        Kind::Note {
            account,
            comment,
            tags,
            links,
        } => Entry::Note {
            account: account.into(),
            comment,
            tags: tags.into_iter().collect(),
            links: links.into_iter().collect(),
        },
        Kind::Document {
            account,
            filename,
            tags,
            links,
        } => Entry::Document {
            account: account.into(),
            filename,
            tags: tags.into_iter().collect(),
            links: links.into_iter().collect(),
        },
        Kind::Event {
            event_type,
            description,
        } => Entry::Event {
            event_type,
            description,
        },
        Kind::Price {
            currency,
            amount: a,
        } => Entry::Price {
            currency: currency.into(),
            amount: amount(a)?,
        },
        Kind::Query { name, query_string } => Entry::Query { name, query_string },
        Kind::Custom {
            custom_type,
            values,
        } => Entry::Custom {
            custom_type,
            values: values
                .into_iter()
                .map(|a| {
                    Ok(t::ValueType {
                        dtype: a.dtype,
                        value: value(a.value)?,
                    })
                })
                .collect::<Result<_, Error>>()?,
        },
        Kind::Transaction { transaction: tx } => Entry::Transaction(t::ParsedTransaction {
            flag: flag(tx.flag)?,
            payee: tx.payee,
            narration: tx.narration,
            tags: tx.tags.into_iter().collect(),
            links: tx.links.into_iter().collect(),
            postings: tx
                .postings
                .into_iter()
                .map(posting)
                .collect::<Result<_, _>>()?,
        }),
        Kind::ParsedTransaction { transaction: tx } => Entry::Transaction(t::ParsedTransaction {
            flag: flag(tx.flag)?,
            payee: tx.payee,
            narration: tx.narration,
            tags: tx.tags.into_iter().collect(),
            links: tx.links.into_iter().collect(),
            postings: tx
                .postings
                .into_iter()
                .map(parsed_posting)
                .collect::<Result<_, _>>()?,
        }),
    })
}
/// Render one typed directive and check that it parses as one directive.
pub fn build(draft: Draft) -> Result<String, Error> {
    build_replacement(draft, None)
}

fn build_replacement(draft: Draft, original: Option<&str>) -> Result<String, Error> {
    let mut metadata = draft.metadata;
    if matches!(draft.kind, Kind::Transaction { .. }) {
        remove_internal_metadata(&mut metadata);
    }
    let d = t::ParsedDirective {
        source: t::Source::file("", 1),
        span: SPAN,
        date: date(&draft.date)?,
        meta: meta(metadata)?,
        entry: body(draft.kind)?,
    };
    let text = syntax::print_directive(&d, &Default::default()).map_err(|_| Error::Print)?;
    let p = syntax::parse_for_edit("", text.as_bytes(), Default::default());
    if (!p.diagnostics.is_empty()
        && !original.is_some_and(|source| {
            let old = syntax::parse_for_edit("", source.as_bytes(), Default::default());
            same_or_fewer_diagnostics(&p.diagnostics, &old.diagnostics)
        }))
        || !p.declarations.is_empty()
        || p.directives.len() != 1
        || from_source(&p.directives[0]) != from_source(&d)
        || syntax::print_directive(&p.directives[0], &Default::default())
            .map_err(|_| Error::Print)?
            != text
    {
        return Err(Error::Print);
    }
    Ok(text)
}

fn same_or_fewer_diagnostics(diagnostics: &[t::Diagnostic], original: &[t::Diagnostic]) -> bool {
    let mut counts = std::collections::HashMap::<_, usize>::new();
    for diagnostic in original {
        *counts
            .entry((diagnostic.code, diagnostic.message.as_str()))
            .or_default() += 1;
    }
    diagnostics.iter().all(|diagnostic| {
        if let Some(count) = counts.get_mut(&(diagnostic.code, diagnostic.message.as_str()))
            && *count > 0
        {
            *count -= 1;
            true
        } else {
            false
        }
    })
}
fn remove_internal_metadata(items: &mut Vec<MetadataItem>) {
    items.retain(|i| !matches!(i.key.as_str(), "__automatic__" | "__tolerances__"));
}

impl Snapshot {
    fn editable_source(
        &self,
        index: u64,
    ) -> Result<(&engine::SourceDirective, syntax::ParseResult), Error> {
        let index = usize::try_from(index).map_err(|_| Error::Index)?;
        self.0.entries().get(index).ok_or(Error::Index)?;
        let source = self.0.source_directive(index).ok_or(Error::Generated)?;
        let bytes = self.1.get(source.path.as_ref()).ok_or(Error::Generated)?;
        let parsed = syntax::parse_for_edit(&source.path, bytes, Default::default());
        if !parsed
            .directives
            .get(source.index)
            .is_some_and(|d| source.matches(d))
        {
            return Err(Error::Generated);
        }
        Ok((source, parsed))
    }

    /// Return the fields written on the parsed directive at this snapshot index.
    pub fn editable(&self, index: u64) -> Result<Draft, Error> {
        let (source, parsed) = self.editable_source(index)?;
        Ok(from_source(&parsed.directives[source.index]))
    }

    /// Insert before, replace or delete the source directive. Insert at count appends to the entry file.
    /// Use an editable draft to replace a transaction.
    pub fn edit(&self, index: u64, operation: Operation) -> Result<Edit, Error> {
        if index == self.count()
            && let Operation::Insert { draft } = operation
        {
            let path = self.0.entry_path();
            let bytes = self.1.get(path).ok_or(Error::Generated)?;
            let parsed = syntax::parse_for_edit(path, bytes, Default::default());
            return prepare(
                &parsed,
                parsed.directives.len(),
                Change::Insert(build(draft)?),
                source_filename(path),
            );
        }
        let (source, parsed) = self.editable_source(index)?;
        let filename = source_filename(&source.path);
        let i = source.index;
        let change = match operation {
            Operation::Delete => Change::Delete,
            Operation::Insert { draft } => Change::Insert(build(draft)?),
            Operation::Replace { draft } => {
                let directive = &parsed.directives[i];
                let original = from_source(directive);
                if original == draft {
                    let edit = syntax::replace_changed_fields(&parsed, i, "", "")
                        .map_err(|_| Error::Index)?;
                    return Ok(edit_result(edit, filename));
                }
                let booked = &self.0.entries()[index as usize];
                reject_booked_output(&original, booked, &draft)?;
                let before = syntax::print_directive(directive, &Default::default())
                    .map_err(|_| Error::Print)?;
                let after = build_replacement(draft, Some(&before))?;
                let edit = syntax::replace_changed_fields(&parsed, i, &before, &after)
                    .map_err(|_| Error::Index)?;
                if before != after {
                    validate_edit(&parsed, i, &edit, &Change::Replace(after))?;
                }
                return Ok(edit_result(edit, filename));
            }
        };
        prepare(&parsed, i, change, filename)
    }
}

fn source_filename(path: &str) -> String {
    disk::native(if path == "/<string>" {
        "<string>"
    } else {
        path
    })
}

fn reject_booked_output(
    original: &Draft,
    booked: &t::Directive,
    replacement: &Draft,
) -> Result<(), Error> {
    if matches!(original.kind, Kind::ParsedTransaction { .. })
        && matches!(replacement.kind, Kind::Transaction { .. })
    {
        return Err(Error::Print);
    }
    if let (
        Kind::Document {
            filename: original, ..
        },
        Entry::Document {
            filename: resolved, ..
        },
        Kind::Document {
            filename: replacement,
            ..
        },
    ) = (&original.kind, &booked.entry, &replacement.kind)
        && original != replacement
        && disk::native(resolved) == *replacement
    {
        return Err(Error::Print);
    }
    if !replacement.metadata.is_empty() {
        let original: BTreeMap<_, _> = original
            .metadata
            .iter()
            .map(|i| (i.key.as_str(), &i.value))
            .collect();
        let booked: BTreeMap<_, _> = booked.meta.iter().collect();
        if replacement.metadata.iter().any(|i| {
            original.get(i.key.as_str()) != Some(&&i.value)
                && booked
                    .get(i.key.as_str())
                    .is_some_and(|v| MetaValue::from(*v) == i.value)
        }) {
            return Err(Error::Print);
        }
    }
    let booked_tags = match &booked.entry {
        Entry::Note { tags, .. } | Entry::Document { tags, .. } => Some(tags),
        Entry::Transaction(tx) => Some(&tx.tags),
        _ => None,
    };
    if let (Some(original), Some(booked), Some(replacement)) =
        (draft_tags(original), booked_tags, draft_tags(replacement))
        && replacement
            .iter()
            .any(|tag| booked.contains(tag) && !original.contains(tag))
    {
        return Err(Error::Print);
    }
    Ok(())
}

fn draft_tags(draft: &Draft) -> Option<&[String]> {
    match &draft.kind {
        Kind::Note { tags, .. } | Kind::Document { tags, .. } => Some(tags),
        Kind::ParsedTransaction { transaction } => Some(&transaction.tags),
        _ => None,
    }
}

pub(super) fn validate_edit(
    parsed: &syntax::ParseResult,
    index: usize,
    edit: &syntax::DirectiveEdit,
    change: &Change,
) -> Result<(), Error> {
    let mut bytes = parsed.tree.bytes.clone();
    bytes.splice(edit.range.clone(), edit.new_text.bytes());
    let updated = syntax::parse_for_edit("", &bytes, Default::default());
    let removed = usize::from(!matches!(change, Change::Insert(_)));
    let added = usize::from(!matches!(change, Change::Delete));
    if updated.directives.len() != parsed.directives.len() - removed + added
        || !same_or_fewer_diagnostics(&updated.diagnostics, &parsed.diagnostics)
        || updated.declarations.len() != parsed.declarations.len()
    {
        return Err(Error::Print);
    }
    // Drafts omit source positions but retain the scale of every decimal.
    let old = &parsed.directives;
    let new = &updated.directives;
    if !old[..index]
        .iter()
        .chain(&old[index + removed..])
        .map(from_source)
        .eq(new[..index]
            .iter()
            .chain(&new[index + added..])
            .map(from_source))
    {
        return Err(Error::Print);
    }
    if let Change::Insert(text) | Change::Replace(text) = change {
        let expected = syntax::parse_for_edit("", text.as_bytes(), Default::default());
        if expected.directives.len() != 1
            || !expected.declarations.is_empty()
            || from_source(&new[index]) != from_source(&expected.directives[0])
        {
            return Err(Error::Print);
        }
    }
    Ok(())
}
