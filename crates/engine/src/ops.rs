//! Ledger operations used by the compat package.
use chrono::{Datelike, Days, NaiveDate};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use superbean_booking::{Unresolved, prices::Pair};
use superbean_types::*;
pub fn filter_tag<'a>(
    tag: &'a str,
    entries: &'a [Directive],
) -> impl Iterator<Item = &'a Directive> {
    entries
        .iter()
        .filter(move |d| matches!(&d.entry,Entry::Transaction(t) if t.tags.contains(tag)))
}
pub fn filter_link<'a>(
    link: &'a str,
    entries: &'a [Directive],
) -> impl Iterator<Item = &'a Directive> {
    entries
        .iter()
        .filter(move |d| matches!(&d.entry,Entry::Transaction(t) if t.links.contains(link)))
}
pub fn group_entries_by_link(entries: &[Directive]) -> BTreeMap<&str, Vec<&Directive>> {
    let mut m = BTreeMap::new();
    for d in entries {
        if let Entry::Transaction(t) = &d.entry {
            for link in &t.links {
                m.entry(link.as_str()).or_insert_with(Vec::new).push(d)
            }
        }
    }
    m
}
pub fn get_common_accounts(entries: &[Directive]) -> BTreeSet<&Account> {
    entries
        .iter()
        .map(|d| {
            crate::pipeline::accounts(d)
                .into_iter()
                .collect::<BTreeSet<_>>()
        })
        .reduce(|mut a, b| {
            a.retain(|key| b.contains(key));
            a
        })
        .unwrap_or_default()
}
pub(crate) fn directive_accounts<'a>(
    entries: &'a [Directive],
    unresolved: &'a [Unresolved],
) -> impl Iterator<Item = (&'a Directive, Vec<&'a Account>)> {
    let mut incomplete: HashMap<(&str, i64), Vec<&Unresolved>> = HashMap::new();
    for u in unresolved.iter().filter(|u| !u.booked) {
        incomplete
            .entry((u.transaction.filename.as_ref(), u.transaction.line))
            .or_default()
            .push(u);
    }
    entries.iter().map(move |d| {
        let mut accounts = crate::pipeline::accounts(d);
        if matches!(d.entry, Entry::Transaction(_))
            && let Some(rows) = incomplete.get(&(d.source.filename.as_ref(), d.source.line))
        {
            for u in rows {
                accounts.insert(u.index.min(accounts.len()), &u.posting.account);
            }
        }
        (d, accounts)
    })
}

/// Accounts that have no Open and no Close, with the date of first use, in the order of first use.
/// A posting that booking could not complete is not in `entries`, but it still uses its account.
pub fn missing_opens<'a>(
    entries: &'a [Directive],
    unresolved: &'a [Unresolved],
) -> Vec<(Date, &'a Account)> {
    let mut seen: HashSet<&Account> = entries
        .iter()
        .filter_map(|d| match &d.entry {
            Entry::Open { account, .. } | Entry::Close { account } => Some(account),
            _ => None,
        })
        .collect();
    let mut missing = Vec::new();
    for (d, accounts) in directive_accounts(entries, unresolved) {
        for account in accounts {
            if seen.insert(account) {
                missing.push((d.date, account));
            }
        }
    }
    missing
}
pub fn merge(entries: &[Directive], prototype: &Directive) -> Result<Directive, DecimalError> {
    let mut d = prototype.clone();
    let Entry::Transaction(t) = &mut d.entry else {
        return Err(DecimalError::InvalidOperation);
    };
    t.postings.clear();
    let mut keys = HashMap::new();
    for entry in entries {
        let Entry::Transaction(tx) = &entry.entry else {
            continue;
        };
        for p in &tx.postings {
            let key = (&p.account, &p.units.currency, &p.cost, &p.price, p.flag);
            let i: usize = *keys.entry(key).or_insert(t.postings.len());
            if let Some(item) = t.postings.get_mut(i) {
                item.units.number = item.units.number.add(&p.units.number)?
            } else {
                t.postings.push(Posting {
                    meta: None,
                    source: None,
                    span: None,
                    ..p.clone()
                })
            }
        }
    }
    t.postings.sort_by(|a, b| {
        (&a.account, &a.units.currency, &a.units.number).cmp(&(
            &b.account,
            &b.units.currency,
            &b.units.number,
        ))
    });
    Ok(d)
}
pub fn compress(
    entries: &[Directive],
    predicate: impl Fn(&Directive) -> bool,
) -> Result<Vec<Directive>, DecimalError> {
    let mut output = vec![];
    let mut start = 0;
    for (i, d) in entries.iter().enumerate() {
        if matches!(d.entry, Entry::Transaction(_)) && predicate(d) {
            continue;
        }
        if i > start {
            output.push(merge(&entries[start..i], &entries[i - 1])?)
        }
        output.push(d.clone());
        start = i + 1;
    }
    if start < entries.len() {
        output.push(merge(&entries[start..], &entries[entries.len() - 1])?)
    }
    Ok(output)
}
pub type Interval = (Date, Option<Date>);
pub type Lifetimes = BTreeMap<(Currency, Option<Currency>), Vec<Interval>>;
fn day(d: Date) -> NaiveDate {
    let (y, m, d) = d.ymd();
    NaiveDate::from_ymd_opt(y.into(), m.into(), d.into()).expect("validated date")
}
fn offset(d: Date, n: i64) -> Option<Date> {
    let x = if n < 0 {
        day(d).checked_sub_days(Days::new(n.unsigned_abs()))?
    } else {
        day(d).checked_add_days(Days::new(n as u64))?
    };
    Date::new(x.year().try_into().ok()?, x.month() as u8, x.day() as u8).ok()
}
pub fn get_commodity_lifetimes(entries: &[Directive]) -> Result<Lifetimes, DecimalError> {
    let mut result = Lifetimes::new();
    let mut lots = HashMap::new();
    let mut counts = BTreeMap::new();
    for d in entries {
        let Entry::Transaction(tx) = &d.entry else {
            continue;
        };
        let mut touched = BTreeSet::new();
        for p in &tx.postings {
            let pair = (
                p.units.currency.clone(),
                p.cost.as_ref().map(|c| c.currency.clone()),
            );
            let key = (&p.account, &p.units.currency, &p.cost);
            let n = lots
                .entry(key)
                .or_insert_with(|| "0".parse::<Decimal>().unwrap());
            let old = n.is_zero();
            *n = n.add(&p.units.number)?;
            if old != n.is_zero() {
                let count = counts.entry(pair.clone()).or_insert(0usize);
                if old {
                    *count += 1
                } else {
                    *count -= 1
                }
                touched.insert(pair);
            }
        }
        for pair in touched {
            let held = counts[&pair] > 0;
            let intervals = result.entry(pair).or_default();
            match intervals.last_mut() {
                Some((_, end @ None)) if !held => *end = offset(d.date, 1),
                Some((_, None)) => {}
                _ if held => intervals.push((d.date, None)),
                _ => {}
            }
        }
    }
    result.retain(|_, v| !v.is_empty());
    Ok(result)
}
pub fn compress_intervals_days(intervals: &[Interval], days: i64) -> Vec<Interval> {
    let mut result: Vec<Interval> = vec![];
    for &(a, b) in intervals {
        if let Some((_, Some(end))) = result.last()
            && (day(a) - day(*end)).num_days() < days
        {
            result.last_mut().unwrap().1 = b
        } else {
            result.push((a, b))
        }
    }
    result
}
pub fn compress_lifetimes_days(map: &Lifetimes, days: i64) -> Lifetimes {
    map.iter()
        .map(|(k, v)| (k.clone(), compress_intervals_days(v, days)))
        .collect()
}
pub fn trim_intervals(
    intervals: &[Interval],
    start: Option<Date>,
    end: Option<Date>,
) -> Vec<Interval> {
    intervals
        .iter()
        .filter_map(|&(a, b)| {
            let a = start.map_or(a, |s| s.max(a));
            let b = match (b, end) {
                (Some(x), Some(y)) => Some(x.min(y)),
                _ => b.or(end),
            };
            b.is_none_or(|b| b >= a).then_some((a, b))
        })
        .collect()
}
pub type Required = (Date, Currency, Currency);
fn required(map: &Lifetimes, last: Date, weekly: bool, weekdays: bool) -> Vec<Required> {
    let mut result = vec![];
    for ((base, quote), intervals) in map {
        let Some(q) = quote else { continue };
        for &(start, end) in intervals {
            let mut d = start;
            if weekly || (weekdays && day(d).weekday().num_days_from_monday() >= 5) {
                d = offset(
                    d,
                    -i64::from((day(d).weekday().num_days_from_monday() + 3) % 7),
                )
                .unwrap_or(d)
            }
            while d < end.unwrap_or(last) {
                if !weekdays || day(d).weekday().num_days_from_monday() < 5 {
                    result.push((d, base.clone(), q.clone()))
                }
                let Some(next) = offset(d, if weekly { 7 } else { 1 }) else {
                    break;
                };
                d = next;
            }
        }
    }
    result.sort();
    result
}
pub fn required_daily_prices(map: &Lifetimes, last: Date, weekdays_only: bool) -> Vec<Required> {
    required(map, last, false, weekdays_only)
}
pub fn required_weekly_prices(map: &Lifetimes, last: Date) -> Vec<Required> {
    required(map, last, true, false)
}
fn before(entries: &[Directive], date: Option<Date>) -> &[Directive] {
    date.map_or(entries, |d| {
        &entries[..entries.partition_point(|e| e.date < d)]
    })
}
fn postings(entries: &[Directive]) -> impl Iterator<Item = &Posting> {
    entries
        .iter()
        .filter_map(|e| {
            if let Entry::Transaction(t) = &e.entry {
                Some(&t.postings)
            } else {
                None
            }
        })
        .flatten()
}
pub fn find_currencies_at_cost(entries: &[Directive], date: Option<Date>) -> BTreeSet<Pair> {
    postings(before(entries, date))
        .filter_map(|p| Some((p.units.currency.clone(), p.cost.as_ref()?.currency.clone())))
        .collect()
}
pub fn find_currencies_converted(entries: &[Directive], date: Option<Date>) -> BTreeSet<Pair> {
    postings(before(entries, date))
        .filter(|p| p.cost.is_none())
        .filter_map(|p| Some((p.units.currency.clone(), p.price.as_ref()?.currency.clone())))
        .collect()
}
pub fn find_currencies_priced(entries: &[Directive], date: Option<Date>) -> BTreeSet<Pair> {
    before(entries, date)
        .iter()
        .filter_map(|d| {
            if let Entry::Price { currency, amount } = &d.entry {
                Some((currency.clone(), amount.currency.clone()))
            } else {
                None
            }
        })
        .collect()
}
fn held(
    entries: &[Directive],
    date: Option<Date>,
) -> Result<(BTreeSet<Pair>, BTreeSet<Currency>), DecimalError> {
    let entries = before(entries, date);
    let tree = superbean_booking::realization::realize(entries, [])?;
    let mut pairs = BTreeSet::new();
    let mut plain = BTreeSet::new();
    for node in tree.accounts(false) {
        for p in node.balance.iter() {
            if let Some(c) = &p.cost {
                pairs.insert((p.units.currency.clone(), c.currency.clone()));
            } else {
                plain.insert(p.units.currency.clone());
            }
        }
    }
    let mut priced = BTreeSet::new();
    for pair in find_currencies_converted(entries, None)
        .into_iter()
        .chain(find_currencies_priced(entries, None))
    {
        if plain.contains(&pair.0) {
            priced.insert(pair.0.clone());
            pairs.insert(pair);
        }
    }
    plain.retain(|c| !priced.contains(c));
    Ok((pairs, plain))
}
pub fn find_balance_currencies(
    entries: &[Directive],
    date: Option<Date>,
) -> Result<BTreeSet<Pair>, DecimalError> {
    Ok(held(entries, date)?.0)
}
pub fn find_unpriced_currencies(
    entries: &[Directive],
    date: Option<Date>,
) -> Result<BTreeSet<Currency>, DecimalError> {
    Ok(held(entries, date)?.1)
}
