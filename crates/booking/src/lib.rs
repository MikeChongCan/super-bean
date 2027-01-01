//! Lot matching, missing amounts and tolerance.
mod interpolate;
mod lots;
pub mod prices;
pub mod realization;
pub mod summarize;
mod tolerance;
use Field::{Known, Missing};
use lots::Ledger;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use superbean_types::*;
pub use tolerance::*;

#[derive(Default, Debug)]
pub struct BookResult {
    pub unresolved: Vec<Unresolved>,
    pub directives: Vec<Directive>,
    pub diagnostics: Vec<Diagnostic>,
}
/// Preserve missing fields without inventing a booked number.
#[derive(Clone, Debug)]
pub struct Unresolved {
    /// A matched lot already affects inventory. Only its price is incomplete.
    pub booked: bool,
    pub transaction: Source,
    pub index: usize,
    pub posting: ParsedPosting,
}
fn known<T>(f: &Field<T>) -> Option<&T> {
    match f {
        Known(v) => Some(v),
        Missing => None,
    }
}
fn zero() -> Decimal {
    "0".parse().unwrap()
}
fn diagnostic(source: &Source, code: ErrorCode, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        code,
        source: source.clone(),
        message: message.into(),
        severity: Severity::Error,
        plugin_class: None,
        entry: None,
    }
}
fn quote(p: &ParsedPosting) -> Option<&ParsedAmount> {
    p.price.as_ref().map(|v| match v {
        PriceSpec::Unit(a) | PriceSpec::Total(a) => a,
    })
}

fn group_currency(p: &ParsedPosting) -> Option<&Currency> {
    if let Some(cost) = &p.cost {
        return known(&cost.currency).or_else(|| known(&quote(p)?.currency));
    }
    if let Some(q) = quote(p) {
        return known(&q.currency);
    }
    known(&known(&p.units)?.currency)
}

fn groups(
    tx: &ParsedTransaction,
    ledger: &Ledger,
    source: &Source,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Vec<ParsedPosting>>> {
    let before = errors.len();
    let mut currencies = Vec::new();
    let mut unknown = 0;
    let mut auto = Vec::new();
    for p in &tx.postings {
        if p.units == Missing {
            auto.push(p);
        } else if let Some(c) = group_currency(p) {
            if !currencies.contains(c) {
                currencies.push(c.clone());
            }
        } else {
            unknown += 1;
        }
    }
    let mut groups: Vec<Vec<ParsedPosting>> = vec![vec![]; currencies.len()];
    let explicit = currencies.len();
    let mut order = vec![];
    let mut auto_indices = vec![0; currencies.len()];
    let mut seen_auto = false;
    let mut unit_errors = vec![];
    for (index, mut p) in tx.postings.iter().cloned().enumerate() {
        if p.units == Missing {
            seen_auto = true;
            continue;
        }
        let written = group_currency(&p).cloned();
        let currency = written.clone().or_else(|| {
            if unknown == 1 && currencies.len() == 1 {
                Some(currencies[0].clone())
            } else {
                ledger.infer(&p)
            }
        });
        let Some(currency) = currency else {
            errors.push(diagnostic(
                p.source.as_ref().unwrap_or(source),
                ErrorCode::Categorization,
                format!("Failed to categorize posting {}", index + 1),
            ));
            continue;
        };
        let unit = if p.cost.is_some() || p.price.is_some() {
            ledger.units(&p.account)
        } else {
            Some(currency.clone())
        };
        if let Known(u) = &mut p.units
            && u.currency == Missing
        {
            let Some(c) = unit else {
                unit_errors.push((
                    currency,
                    written.is_none(),
                    diagnostic(
                        p.source.as_ref().unwrap_or(source),
                        ErrorCode::Categorization,
                        "Could not resolve units currency",
                    ),
                ));
                continue;
            };
            u.currency = Known(c);
        }
        if let Some(c) = &mut p.cost {
            c.currency = Known(currency.clone())
        }
        if let Some(PriceSpec::Unit(q) | PriceSpec::Total(q)) = &mut p.price
            && q.currency == Missing
        {
            q.currency = Known(currency.clone())
        }
        let i = currencies
            .iter()
            .position(|c| *c == currency)
            .unwrap_or_else(|| {
                currencies.push(currency);
                groups.push(vec![]);
                auto_indices.push(0);
                groups.len() - 1
            });
        // Inferred postings join an explicit group without moving it.
        if (written.is_some() || i >= explicit) && !order.contains(&i) {
            order.push(i)
        }
        if !seen_auto {
            auto_indices[i] += 1;
        }
        groups[i].push(p);
    }
    if auto.len() > 1 {
        errors.push(diagnostic(
            auto.last()?.source.as_ref().unwrap_or(source),
            ErrorCode::Categorization,
            "You may not have more than one auto-posting per currency",
        ));
    }
    unit_errors.sort_by_key(|(c, inferred, _)| {
        (
            currencies.iter().position(|x| x == c).unwrap_or(usize::MAX),
            *inferred,
        )
    });
    errors.extend(unit_errors.into_iter().map(|(_, _, e)| e));
    if errors.len() != before {
        return None;
    }
    let mut result = vec![];
    for i in order {
        let mut group = std::mem::take(&mut groups[i]);
        if let Some(a) = auto.first() {
            let mut p = (*a).clone();
            p.units = Known(ParsedAmount {
                number: Missing,
                currency: Known(currencies[i].clone()),
            });
            group.insert(auto_indices[i], p);
        }
        result.push(group);
    }
    Some(result)
}

// The parser normally resolves @@. Callers can also construct a raw PriceSpec.
fn unit_prices(tx: &mut ParsedTransaction) -> Result<(), DecimalError> {
    for p in &mut tx.postings {
        if let Some(PriceSpec::Total(q)) = &p.price {
            let mut price = q.clone();
            if let Known(total) = &q.number {
                let quantity = known(&p.units)
                    .and_then(|u| known(&u.number))
                    .ok_or(DecimalError::InvalidOperation)?;
                price.number = Known(if quantity.is_zero() {
                    zero()
                } else {
                    total.div(&quantity.abs()?)?
                });
            }
            p.price = Some(PriceSpec::Unit(price));
        }
    }
    Ok(())
}

/// Book already sorted input. All inventory and method state belongs to this call.
pub fn book(input: &[ParsedDirective], options: &Options) -> BookResult {
    book_with_check(input, options, || Ok::<_, std::convert::Infallible>(())).unwrap()
}

/// Allow an engine to cancel without exposing a partially booked ledger.
pub fn book_with_check<E>(
    input: &[ParsedDirective],
    options: &Options,
    check: impl FnMut() -> Result<(), E>,
) -> Result<BookResult, E> {
    book_with_ledger(input, options, Ledger::default(), &BTreeMap::new(), check)
}

/// Book with existing inventories and per-account method overrides.
pub fn book_seeded(
    input: &[ParsedDirective],
    options: &Options,
    balances: &BTreeMap<Account, Inventory>,
    methods: &BTreeMap<Account, Booking>,
) -> Result<BookResult, DecimalError> {
    let mut ledger = Ledger::default();
    for (account, inventory) in balances {
        for position in inventory.iter() {
            ledger.add(&Posting {
                account: account.clone(),
                units: position.units.clone(),
                cost: position.cost.clone(),
                price: None,
                flag: None,
                meta: None,
                source: None,
                span: None,
            })?;
        }
    }
    book_with_ledger(input, options, ledger, methods, || Ok(()))
}

fn book_with_ledger<E>(
    input: &[ParsedDirective],
    options: &Options,
    mut ledger: Ledger,
    overrides: &BTreeMap<Account, Booking>,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<BookResult, E> {
    let mut result = BookResult::default();
    let mut methods: HashMap<_, _> = input
        .iter()
        .filter_map(|d| match &d.entry {
            Entry::Open {
                account,
                booking: Some(m),
                ..
            } => Some((account.clone(), *m)),
            _ => None,
        })
        .collect();
    methods.extend(
        overrides
            .iter()
            .map(|(account, method)| (account.clone(), *method)),
    );
    let mut incomplete = vec![];
    for d in input {
        check()?;
        let mut meta = d.meta.clone();
        let entry = match d.entry.clone() {
            Entry::Transaction(mut tx) => {
                if let Err(e) = unit_prices(&mut tx) {
                    result.diagnostics.push(diagnostic(
                        &d.source,
                        ErrorCode::Interpolation,
                        e.to_string(),
                    ));
                    continue;
                }
                let diagnostics_before_grouping = result.diagnostics.len();
                let Some(groups) = groups(&tx, &ledger, &d.source, &mut result.diagnostics) else {
                    for diagnostic in &mut result.diagnostics[diagnostics_before_grouping..] {
                        diagnostic.entry = Some(RelatedEntry::Parsed(Box::new(d.clone())));
                    }
                    continue;
                };
                let tolerances = match infer_tolerances(&tx.postings, options) {
                    Ok(v) => v,
                    Err(e) => {
                        result.diagnostics.push(diagnostic(
                            &d.source,
                            ErrorCode::Interpolation,
                            e.to_string(),
                        ));
                        continue;
                    }
                };
                let precise = if options.use_precise_interpolation {
                    match tolerance::infer(&tx.postings, options, true) {
                        Ok(v) => Some(v),
                        Err(e) => {
                            result.diagnostics.push(diagnostic(
                                &d.source,
                                ErrorCode::Interpolation,
                                e.to_string(),
                            ));
                            continue;
                        }
                    }
                } else {
                    None
                };
                let mut postings = vec![];
                let start = result.unresolved.len();
                for group in groups {
                    let mut matched =
                        match ledger.reduce(group, &methods, options.booking_method, &d.source) {
                            Ok(m) => m,
                            Err(e) => {
                                result.diagnostics.push(*e);
                                continue;
                            }
                        };
                    if matched.iter().map(interpolate::missing).sum::<usize>() == 1
                        && let Some(i) = matched.iter().position(|m| {
                            matches!(&m.posting.units,Known(u) if u.number==Missing)
                                && m.posting.cost.as_ref().is_some_and(|c| {
                                    matches!(&c.number_per, Known(n) if n.is_zero())
                                        && c.number_total.is_some()
                                })
                                || m.posting.cost.is_some()
                                    && quote(&m.posting).is_some_and(|q| q.number == Missing)
                        })
                    {
                        let booked = matched[i].lot.is_some();
                        let mut p = if booked {
                            let original = matched[i].posting.clone();
                            matched[i].posting.price = None;
                            original
                        } else {
                            matched.remove(i).posting
                        };
                        let price_missing = quote(&p).is_some_and(|q| q.number == Missing);
                        if price_missing && let Some(c) = &mut p.cost {
                            c.date.get_or_insert(d.date);
                        }
                        result.diagnostics.push(diagnostic(
                            p.source.as_ref().unwrap_or(&d.source),
                            ErrorCode::Interpolation,
                            if price_missing {
                                "Cannot infer price for postings with units held at cost"
                            } else {
                                "Cannot infer per-unit cost only from total"
                            },
                        ));
                        result.unresolved.push(Unresolved {
                            booked,
                            transaction: d.source.clone(),
                            index: postings.len()
                                + i
                                + result.unresolved[start..]
                                    .iter()
                                    .filter(|u| !u.booked)
                                    .count(),
                            posting: p,
                        });
                    }
                    match interpolate::complete(
                        matched,
                        d,
                        precise.as_ref().unwrap_or(&tolerances),
                        &mut result.diagnostics,
                    ) {
                        Ok(group) => postings.extend(group),
                        Err(e) => result.diagnostics.push(diagnostic(
                            &d.source,
                            ErrorCode::Interpolation,
                            e.to_string(),
                        )),
                    }
                }
                if result.unresolved[start..].iter().any(|u| !u.booked) {
                    let mut e = diagnostic(
                        &d.source,
                        ErrorCode::Booking,
                        "Transaction has incomplete elements",
                    );
                    e.plugin_class = Some("BookingError".into());
                    e.entry = Some(RelatedEntry::Parsed(Box::new(d.clone())));
                    incomplete.push(e);
                }
                for p in &postings {
                    if let Err(e) = ledger.add(p) {
                        result.diagnostics.push(diagnostic(
                            &d.source,
                            ErrorCode::Interpolation,
                            e.to_string(),
                        ));
                    }
                }
                let mut values = Metadata::default();
                for (c, v) in tolerances {
                    if c.as_str() != "*" {
                        values
                            .insert(MetaSite::Directive, c.as_str(), Value::Number(v))
                            .unwrap();
                    }
                }
                meta.insert(MetaSite::Directive, "__tolerances__", Value::Dict(values))
                    .unwrap();
                Entry::Transaction(Transaction {
                    flag: tx.flag,
                    payee: tx.payee,
                    narration: tx.narration,
                    tags: tx.tags,
                    links: tx.links,
                    postings,
                })
            }
            Entry::Open {
                account,
                currencies,
                booking,
            } => Entry::Open {
                account,
                currencies,
                booking,
            },
            Entry::Close { account } => Entry::Close { account },
            Entry::Commodity { currency } => Entry::Commodity { currency },
            Entry::Balance {
                account,
                amount,
                tolerance,
                diff_amount,
            } => Entry::Balance {
                account,
                amount,
                tolerance,
                diff_amount,
            },
            Entry::Pad {
                account,
                source_account,
            } => Entry::Pad {
                account,
                source_account,
            },
            Entry::Note {
                account,
                comment,
                tags,
                links,
            } => Entry::Note {
                account,
                comment,
                tags,
                links,
            },
            Entry::Document {
                account,
                filename,
                tags,
                links,
            } => Entry::Document {
                account,
                filename,
                tags,
                links,
            },
            Entry::Event {
                event_type,
                description,
            } => Entry::Event {
                event_type,
                description,
            },
            Entry::Price { currency, amount } => Entry::Price { currency, amount },
            Entry::Query { name, query_string } => Entry::Query { name, query_string },
            Entry::Custom {
                custom_type,
                values,
            } => Entry::Custom {
                custom_type,
                values,
            },
        };
        result.directives.push(Directive {
            source: d.source.clone(),
            date: d.date,
            span: Some(d.span),
            meta,
            entry,
        });
    }
    result.diagnostics.extend(incomplete);
    Ok(result)
}
