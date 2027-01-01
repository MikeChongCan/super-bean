//! Period boundaries, opening balances and closing transfers.
//! Supply directives in date and ledger order.

use crate::{prices, realization::InventoryBuilder};
use std::{cmp::Ordering, collections::BTreeMap};
use superbean_types::{
    Account, Amount, Cost, Currency, Date, DecimalError, Directive, Entry, Inventory, Options,
    Position, Posting, Source, Transaction,
};

/// Per-account balance in deterministic account order, and the end of the period.
pub type Balances = (BTreeMap<Account, Inventory>, usize);

fn cutoff(entries: &[Directive], date: Option<Date>) -> usize {
    date.map_or(entries.len(), |date| {
        entries.partition_point(|entry| entry.date < date)
    })
}

/// Sum the booked lots before the cutoff. Input directives must be in date order.
pub fn balance_by_account(
    entries: &[Directive],
    date: Option<Date>,
) -> Result<Balances, DecimalError> {
    let end = cutoff(entries, date);
    let mut balances = BTreeMap::<Account, InventoryBuilder>::new();
    for posting in postings(&entries[..end]) {
        balances
            .entry(posting.account.clone())
            .or_default()
            .add(&posting.units, posting.cost.as_ref())?;
    }
    Ok((
        balances
            .into_iter()
            .map(|(account, balance)| (account, balance.finish()))
            .collect(),
        end,
    ))
}

fn postings(entries: &[Directive]) -> impl Iterator<Item = &Posting> {
    entries
        .iter()
        .filter_map(|entry| match &entry.entry {
            Entry::Transaction(tx) => Some(&tx.postings),
            _ => None,
        })
        .flatten()
}

/// Account openings still active immediately before the cutoff.
pub fn get_open_entries(entries: &[Directive], date: Option<Date>) -> Vec<&Directive> {
    let mut active = BTreeMap::new();
    for (index, directive) in entries[..cutoff(entries, date)].iter().enumerate() {
        match &directive.entry {
            Entry::Open { account, .. } => {
                active.entry(account).or_insert((index, directive));
            }
            Entry::Close { account } => {
                active.remove(account);
            }
            _ => {}
        }
    }
    let mut result: Vec<_> = active.into_values().collect();
    result.sort_by_key(|(index, _)| *index);
    result.into_iter().map(|(_, directive)| directive).collect()
}

/// Keep the directives strictly before the cutoff.
pub fn truncate(entries: &[Directive], date: Date) -> &[Directive] {
    &entries[..cutoff(entries, Some(date))]
}

/// Replace the past with its active opens, latest prices, and opening balances.
pub fn summarize(
    entries: &[Directive],
    date: Date,
    account_opening: &Account,
) -> Result<(Vec<Directive>, usize), DecimalError> {
    let (balances, end) = balance_by_account(entries, Some(date))?;
    let mut retained: Vec<_> = get_open_entries(entries, Some(date))
        .into_iter()
        .chain(prices::last_price_entries(entries, date))
        .cloned()
        .collect();
    retained.sort_by_key(Directive::sort_key);
    if let Some(day) = previous_day(date) {
        retained.extend(balance_entries(
            balances,
            day,
            account_opening,
            BalanceEntry::Opening,
        )?);
    }
    let index = retained.len();
    retained.extend_from_slice(&entries[end..]);
    Ok((retained, index))
}

/// Move balances of the selected accounts to the transfer account.
pub fn transfer_balances(
    entries: &[Directive],
    date: Option<Date>,
    account_pred: impl Fn(&Account) -> bool,
    transfer_account: &Account,
) -> Result<Vec<Directive>, DecimalError> {
    let (mut balances, end) = balance_by_account(entries, date)?;
    balances.retain(|account, _| account_pred(account));
    let Some(day) = entry_date(entries, date) else {
        return Ok(entries.to_vec());
    };
    let generated = balance_entries(balances, day, transfer_account, BalanceEntry::Transfer)?;
    Ok(splice(entries, end, generated))
}

/// Transfer income and expenses before the cutoff to current equity earnings.
pub fn clear_opt(
    entries: &[Directive],
    date: Option<Date>,
    options: &Options,
) -> Result<(Vec<Directive>, usize), DecimalError> {
    let account = equity(options, &options.account_current_earnings);
    let result = transfer_balances(
        entries,
        date,
        |acc| is_income_statement_account(acc, options),
        &account,
    )?;
    Ok((result, entries.len()))
}

/// Truncate at the period end and offset the net currency conversions.
pub fn close_opt(
    entries: &[Directive],
    date: Option<Date>,
    options: &Options,
) -> Result<(Vec<Directive>, usize), DecimalError> {
    let index = cutoff(entries, date);
    let account = equity(options, &options.account_current_conversions);
    let result = conversions(
        &entries[..index],
        &account,
        &options.conversion_currency,
        date,
    )?;
    Ok((result, index))
}

/// Summarize the past after clearing income, expenses and currency conversions.
pub fn open_opt(
    entries: &[Directive],
    date: Date,
    options: &Options,
) -> Result<(Vec<Directive>, usize), DecimalError> {
    let convert_account = equity(options, &options.account_previous_conversions);
    let entries = conversions(
        entries,
        &convert_account,
        &options.conversion_currency,
        Some(date),
    )?;
    opening_balances(&entries, date, options)
}

/// Summarize the past and keep only activity before the exclusive period end.
pub fn clamp_opt(
    entries: &[Directive],
    begin: Date,
    end: Date,
    options: &Options,
) -> Result<(Vec<Directive>, usize), DecimalError> {
    let (entries, index) = opening_balances(entries, begin, options)?;
    let (entries, _) = close_opt(&entries, Some(end), options)?;
    Ok((entries, index))
}

/// Clear income and expenses and offset net currency conversions at the last date.
pub fn cap_opt(entries: &[Directive], options: &Options) -> Result<Vec<Directive>, DecimalError> {
    let (entries, _) = clear_opt(entries, None, options)?;
    let (entries, _) = close_opt(&entries, None, options)?;
    Ok(entries)
}

fn opening_balances(
    entries: &[Directive],
    date: Date,
    options: &Options,
) -> Result<(Vec<Directive>, usize), DecimalError> {
    let earnings = equity(options, &options.account_previous_earnings);
    let opening = equity(options, &options.account_previous_balances);
    let entries = transfer_balances(
        entries,
        Some(date),
        |acc| is_income_statement_account(acc, options),
        &earnings,
    )?;
    summarize(&entries, date, &opening)
}

/// True for accounts under the configured income and expense roots.
pub fn is_income_statement_account(account: &Account, options: &Options) -> bool {
    account.root() == options.name_income || account.root() == options.name_expenses
}

fn equity(options: &Options, subaccount: &str) -> Account {
    format!("{}:{subaccount}", options.name_equity).into()
}

fn previous_day(date: Date) -> Option<Date> {
    let (year, month, day) = date.ymd();
    if day > 1 {
        return Date::new(year, month, day - 1).ok();
    }
    let (year, month) = if month == 1 {
        (year - 1, 12)
    } else {
        (year, month - 1)
    };
    (28..=31)
        .rev()
        .find_map(|day| Date::new(year, month, day).ok())
}

fn entry_date(entries: &[Directive], date: Option<Date>) -> Option<Date> {
    match date {
        Some(date) => previous_day(date),
        None => entries.last().map(|entry| entry.date),
    }
}

fn splice(entries: &[Directive], index: usize, generated: Vec<Directive>) -> Vec<Directive> {
    let mut result = Vec::with_capacity(entries.len() + generated.len());
    result.extend_from_slice(&entries[..index]);
    result.extend(generated);
    result.extend_from_slice(&entries[index..]);
    result
}

#[derive(Copy, Clone)]
enum BalanceEntry {
    Opening,
    Transfer,
}

fn balance_entries(
    balances: BTreeMap<Account, Inventory>,
    date: Date,
    source_account: &Account,
    kind: BalanceEntry,
) -> Result<Vec<Directive>, DecimalError> {
    let mut entries = Vec::new();
    for (account, balance) in balances {
        if balance.iter().len() == 0 {
            continue;
        }
        let mut postings = Vec::with_capacity(balance.iter().len() * 2);
        for position in balance.iter() {
            let mut units = position.units.clone();
            if matches!(kind, BalanceEntry::Transfer) {
                units.number = units.number.neg()?;
            }
            let p = posting(&account, units, position.cost.clone(), None);
            let mut counterpart = prices::cost(&p)?;
            counterpart.number = counterpart.number.neg()?;
            postings.push(p);
            postings.push(posting(source_account, counterpart, None, None));
        }
        let (file, flag, narration) = match kind {
            BalanceEntry::Opening => (
                "<summarize>",
                'S',
                format!("Opening balance for '{account}' (Summarization)"),
            ),
            BalanceEntry::Transfer => (
                "<transfer_balances>",
                'T',
                format!("Transfer balance for '{account}' (Transfer balance)"),
            ),
        };
        entries.push(transaction(
            date,
            Source::plugin(file, 0),
            flag,
            narration,
            postings,
        ));
    }
    Ok(entries)
}

fn posting(account: &Account, units: Amount, cost: Option<Cost>, price: Option<Amount>) -> Posting {
    Posting {
        account: account.clone(),
        units,
        cost,
        price,
        flag: None,
        meta: None,
        source: None,
        span: None,
    }
}

fn transaction(
    date: Date,
    source: Source,
    flag: char,
    narration: String,
    postings: Vec<Posting>,
) -> Directive {
    Directive {
        date,
        source,
        span: None,
        meta: Default::default(),
        entry: Entry::Transaction(Transaction {
            flag,
            narration,
            postings,
            payee: None,
            tags: Default::default(),
            links: Default::default(),
        }),
    }
}

/// Offset the aggregate cost balance before the cutoff, using a zero-price posting for each currency.
pub fn conversions(
    entries: &[Directive],
    account: &Account,
    conversion_currency: &Currency,
    date: Option<Date>,
) -> Result<Vec<Directive>, DecimalError> {
    let end = cutoff(entries, date);
    let mut inventory = InventoryBuilder::default();
    for posting in postings(&entries[..end]) {
        inventory.add(&posting.units, posting.cost.as_ref())?;
    }
    let inventory = inventory.finish();
    let mut costs = InventoryBuilder::default();
    for pos in inventory.iter() {
        let amount = if let Some(cost) = &pos.cost {
            Amount {
                number: pos.units.number.mul(&cost.number)?,
                currency: cost.currency.clone(),
            }
        } else {
            pos.units.clone()
        };
        costs.add(&amount, None)?;
    }
    let costs = costs.finish();
    let Some(day) = entry_date(entries, date).filter(|_| costs.iter().len() > 0) else {
        return Ok(entries.to_vec());
    };
    let price = Amount {
        number: "0".parse()?,
        currency: conversion_currency.clone(),
    };
    let postings = costs
        .iter()
        .map(|pos| {
            let mut units = pos.units.clone();
            units.number = units.number.neg()?;
            Ok(posting(account, units, None, Some(price.clone())))
        })
        .collect::<Result<_, DecimalError>>()?;
    let generated = transaction(
        day,
        Source::plugin("<conversions>", -1),
        'C',
        format!("Conversion for ({})", inventory_description(&inventory)),
        postings,
    );
    Ok(splice(entries, end, vec![generated]))
}

fn inventory_description(inventory: &Inventory) -> String {
    let mut positions: Vec<_> = inventory.iter().collect();
    positions.sort_by(|a, b| display_order(a, b));
    positions
        .into_iter()
        .map(|pos| {
            let mut name = format!("{} {}", pos.units.number, pos.units.currency);
            if let Some(cost) = &pos.cost {
                use std::fmt::Write as _;
                write!(name, " {{{} {}", cost.number, cost.currency).unwrap();
                if let Some(date) = cost.date {
                    write!(name, ", {date}").unwrap();
                }
                if let Some(label) = cost.label.as_ref().filter(|label| !label.is_empty()) {
                    write!(name, ", \"{label}\"").unwrap();
                }
                name.push('}');
            }
            name
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn display_order(a: &Position, b: &Position) -> Ordering {
    fn currency_rank(currency: &Currency) -> (usize, usize) {
        const MAJOR: [&str; 8] = ["USD", "EUR", "JPY", "CAD", "GBP", "AUD", "NZD", "CHF"];
        MAJOR
            .iter()
            .position(|item| *item == currency.as_str())
            .map_or((MAJOR.len(), currency.as_str().chars().count()), |rank| {
                (rank, 0)
            })
    }
    currency_rank(&a.units.currency)
        .cmp(&currency_rank(&b.units.currency))
        .then_with(|| match (&a.cost, &b.cost) {
            (None, None) => a.units.number.cmp(&b.units.number),
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(a_cost), Some(b_cost)) => a_cost
                .number
                .cmp(&b_cost.number)
                .then_with(|| a_cost.currency.cmp(&b_cost.currency))
                .then_with(|| a.units.number.cmp(&b.units.number)),
        })
}
