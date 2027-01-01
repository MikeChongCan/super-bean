//! Operations on the sorted, booked state.
use super::*;
use ErrorCode::{Balance, Pad, Validation};
use superbean_booking::{Tolerances, check_balance};

fn zero() -> Decimal {
    "0".parse().expect("zero")
}
/// A directory can contain documents for an exact account or its descendants.
pub fn document_directory(accounts: &BTreeSet<Account>, account: &str) -> bool {
    let prefix = format!("{account}:");
    accounts.contains(&Account::from(account))
        || accounts
            .range(Account::from(prefix.as_str())..)
            .next()
            .is_some_and(|a| a.as_str().starts_with(&prefix))
}

pub(crate) fn accounts(d: &Directive) -> Vec<&Account> {
    match &d.entry {
        Entry::Transaction(tx) => tx.postings.iter().map(|p| &p.account).collect(),
        Entry::Pad {
            account,
            source_account,
        } => vec![account, source_account],
        Entry::Open { account, .. }
        | Entry::Close { account }
        | Entry::Note { account, .. }
        | Entry::Document { account, .. }
        | Entry::Balance { account, .. } => vec![account],
        _ => vec![],
    }
}
fn entry_error(code: ErrorCode, d: &Directive, message: impl Into<String>) -> Diagnostic {
    let mut diagnostic = error(code, &d.source, message);
    diagnostic.entry = Some(RelatedEntry::Booked(Box::new(d.clone())));
    diagnostic
}

pub fn document(
    state: &mut PluginState,
    source: &Source,
    account: &str,
    filename: String,
    name: &str,
) {
    if name.len() <= 10 {
        return;
    }
    let Some(s) = name.get(..10) else { return };
    if !s.bytes().enumerate().all(|(i, c)| {
        if i == 4 || i == 7 {
            c == b'-'
        } else {
            c.is_ascii_digit()
        }
    }) {
        return;
    }
    let year = s[..4].parse().expect("four date digits");
    let month = s[5..7].parse().expect("two date digits");
    let day = s[8..].parse().expect("two date digits");
    match Date::new(year, month, day) {
        Ok(date) => state.entries.push(Directive {
            date,
            source: source.clone(),
            meta: Metadata::default(),
            span: None,
            entry: Entry::Document {
                account: account.into(),
                filename,
                tags: Default::default(),
                links: Default::default(),
            },
        }),
        Err(_) => {
            let reason = if year == 0 {
                "year 0 is out of range"
            } else if !(1..=12).contains(&month) {
                "month must be in 1..12"
            } else {
                "day is out of range for month"
            };
            state.diagnostics.push(error(
                ErrorCode::Document,
                source,
                format!("Invalid date on document file '{name}': {reason}"),
            ));
        }
    }
}
pub fn balance_tolerance(
    amount: &Amount,
    tolerance: &Option<Decimal>,
    options: &Options,
) -> Result<Decimal, DecimalError> {
    if let Some(t) = tolerance {
        return Ok(t.clone());
    }
    if amount.number.exponent() >= 0 {
        return Ok(zero());
    }
    let unit: Decimal = format!("1e{}", amount.number.exponent()).parse()?;
    unit.mul(&options.tolerance_multiplier)?.mul(&"2".parse()?)
}
fn padding(
    pad: &Directive,
    balance: &Directive,
    account: &Account,
    source: &Account,
    amount: &Amount,
    n: &Decimal,
) -> Result<Directive, DecimalError> {
    let c = &amount.currency;
    let post = |a: &Account, number: Decimal| Posting {
        account: a.clone(),
        units: Amount {
            number,
            currency: c.clone(),
        },
        cost: None,
        price: None,
        flag: None,
        meta: Some(balance.meta.clone()),
        source: Some(balance.source.clone()),
        span: None,
    };
    Ok(Directive {
        date: pad.date,
        source: pad.source.clone(),
        meta: pad.meta.clone(),
        span: None,
        entry: Entry::Transaction(Transaction {
            flag: 'P',
            payee: None,
            narration: format!(
                "(Padding inserted for Balance of {} {c} for difference {n} {c})",
                amount.number
            ),
            tags: Default::default(),
            links: Default::default(),
            postings: vec![post(account, n.clone()), post(source, n.neg()?)],
        }),
    })
}
pub fn pad(s: &mut PluginState, cancel: &Cancel) -> Result<(), Failure> {
    if s.entries
        .iter()
        .any(|d| matches!(&d.entry,Entry::Custom{values,..} if values.is_empty()))
    {
        s.diagnostics.push(error(
            ErrorCode::Plugin,
            &Source::plugin("<load>", 0),
            "Error applying plugin beancount.ops.pad: null custom values",
        ));
        return Ok(());
    }
    let mut targets = vec![];
    let mut seen = BTreeSet::new();
    for d in &s.entries {
        if let Entry::Pad { account, .. } = &d.entry
            && seen.insert(account)
        {
            targets.push(account)
        }
    }
    if targets.is_empty() {
        return Ok(());
    }
    let tree = realization::realize(&s.entries, [])?;
    let mut added = BTreeMap::<_, Vec<_>>::new();
    for account in targets {
        let mut active = None;
        let mut used = BTreeSet::new();
        let mut inventories = BTreeMap::<_, realization::InventoryBuilder>::new();
        for activity in tree.get(account).expect("pad target").all_postings() {
            cancel.check()?;
            let d = activity.directive;
            if let Some(p) = activity.posting {
                inventories
                    .entry(p.units.currency.clone())
                    .or_default()
                    .add(&p.units, p.cost.as_ref())?;
                continue;
            }
            match &d.entry {
                Entry::Pad {
                    account: a,
                    source_account,
                } if a == account => {
                    active = Some((d, source_account));
                    used.clear();
                }
                Entry::Balance {
                    amount, tolerance, ..
                } if used.insert(&amount.currency) => {
                    let Some((pad, source)) = active else {
                        continue;
                    };
                    let mut total = zero();
                    let mut costs = 0;
                    let inv = inventories.entry(amount.currency.clone()).or_default();
                    #[cfg(test)]
                    WORK.set(WORK.get() + 1);
                    for p in inv.positions() {
                        #[cfg(test)]
                        WORK.set(WORK.get() + 1);
                        total = total.add(&p.units.number)?;
                        costs += usize::from(p.cost.is_some());
                    }
                    let n = amount.number.sub(&total)?;
                    if n.abs()? > balance_tolerance(amount, tolerance, &s.options)? {
                        if costs > 0 {
                            let positions = inv
                                .positions()
                                .filter(|p| p.cost.is_some())
                                .map(|p| {
                                    let c = p.cost.as_ref().expect("costed lot");
                                    let mut cost = format!("{} {}", c.number, c.currency);
                                    if let Some(date) = c.date {
                                        cost.push_str(&format!(", {date}"));
                                    }
                                    if let Some(label) = &c.label {
                                        cost.push_str(&format!(", \"{label}\""));
                                    }
                                    format!("{} {} {{{cost}}}", p.units.number, p.units.currency)
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            for _ in 0..costs {
                                let mut diagnostic = entry_error(
                                    Pad,
                                    pad,
                                    format!(
                                        "Attempt to pad an entry with cost for balance: ({positions})"
                                    ),
                                );
                                diagnostic.source = d.source.clone();
                                s.diagnostics.push(diagnostic);
                            }
                        }
                        let entry = padding(pad, d, account, source, amount, &n)?;
                        added
                            .entry(std::ptr::from_ref(pad))
                            .or_default()
                            .push(entry);
                        inv.add(
                            &Amount {
                                currency: amount.currency.clone(),
                                number: n,
                            },
                            None,
                        )?;
                    }
                }
                _ => {}
            }
        }
    }
    drop(tree);
    let mut result = Vec::with_capacity(s.entries.len() + added.len());
    for d in &s.entries {
        result.push(d.clone());
        if matches!(d.entry, Entry::Pad { .. }) {
            if let Some(tx) = added.remove(&std::ptr::from_ref(d)) {
                result.extend(tx)
            } else {
                s.diagnostics.push(entry_error(Pad, d, "Unused Pad entry"))
            }
        }
    }
    result.sort_by_key(Directive::sort_key);
    s.entries = result;
    Ok(())
}
pub fn balance(s: &mut PluginState, cancel: &Cancel) -> Result<(), Failure> {
    balance_partial(s, cancel, &[])
}
pub(crate) fn balance_partial(
    s: &mut PluginState,
    cancel: &Cancel,
    partial: &[superbean_booking::Unresolved],
) -> Result<(), Failure> {
    if !partial.is_empty() {
        let mut missing = std::collections::HashMap::<_, Vec<_>>::new();
        for u in partial {
            if let Field::Known(ParsedAmount {
                number: Field::Missing,
                currency: Field::Known(c),
            }) = &u.posting.units
            {
                missing
                    .entry(&u.transaction)
                    .or_default()
                    .push((u.posting.account.as_str(), c));
            }
        }
        let mut affected = BTreeSet::new();
        for d in &s.entries {
            cancel.check()?;
            #[cfg(test)]
            WORK.set(WORK.get() + 1);
            match &d.entry {
                Entry::Transaction(_) => {
                    for (mut name, c) in missing.remove(&d.source).unwrap_or_default() {
                        loop {
                            affected.insert((name, c));
                            let Some((parent, _)) = name.rsplit_once(':') else {
                                break;
                            };
                            name = parent;
                        }
                    }
                }
                Entry::Balance {
                    account, amount, ..
                } if affected.contains(&(account.as_str(), &amount.currency)) => {
                    s.diagnostics.push(error(
                        ErrorCode::Plugin,
                        &Source::plugin("<load>", 0),
                        "Cannot check balance with missing units",
                    ));
                    return Ok(());
                }
                _ => {}
            }
        }
    }
    let mut opens = BTreeMap::new();
    let mut closes = BTreeSet::new();
    let mut totals = BTreeMap::<Account, BTreeMap<Currency, Decimal>>::new();
    for d in &s.entries {
        match &d.entry {
            Entry::Close { account } => {
                closes.insert(account.clone());
            }
            Entry::Open {
                account,
                currencies,
                ..
            } => {
                opens.entry(account.clone()).or_insert_with(|| {
                    currencies
                        .as_ref()
                        .map(|cs| cs.iter().cloned().collect::<BTreeSet<_>>())
                });
            }
            Entry::Balance { account, .. } => {
                totals.entry(account.clone()).or_default();
            }
            _ => {}
        }
    }
    if totals.is_empty() {
        return Ok(());
    }
    for d in &mut s.entries {
        cancel.check()?;
        match &mut d.entry {
            Entry::Transaction(t) => {
                for p in &t.postings {
                    let mut a = p.account.as_str();
                    loop {
                        if let Some(values) = totals.get_mut(&Account::from(a)) {
                            let n = values.entry(p.units.currency.clone()).or_insert_with(zero);
                            *n = n.add(&p.units.number)?;
                        }
                        let Some((parent, _)) = a.rsplit_once(':') else {
                            break;
                        };
                        a = parent;
                    }
                }
            }
            Entry::Balance {
                account,
                amount,
                tolerance,
                ..
            } => {
                let c = &amount.currency;
                let mut problems = Vec::new();
                match opens.get(account) {
                    None if !closes.contains(account) => {
                        problems.push(format!("Invalid reference to unknown account '{account}'"))
                    }
                    Some(Some(cs)) if !cs.contains(c) => {
                        problems.push(format!("Invalid currency '{c}' for Balance directive"))
                    }
                    _ => {}
                }
                let total = totals[account].get(c).cloned().unwrap_or_else(zero);
                let n = total.sub(&amount.number)?;
                let magnitude = n.abs()?;
                let diff = if magnitude > balance_tolerance(amount, tolerance, &s.options)? {
                    let direction = if n.is_signed() { "little" } else { "much" };
                    problems.push(format!(
                        "Balance failed for '{account}': expected {} {c} != accumulated {total} {c} ({magnitude} too {direction})",
                        amount.number,
                    ));
                    Some(Amount {
                        number: n,
                        currency: c.clone(),
                    })
                } else {
                    None
                };
                s.diagnostics.extend(
                    problems
                        .into_iter()
                        .map(|problem| entry_error(Balance, d, problem)),
                );
                if let Some(diff) = diff
                    && let Entry::Balance { diff_amount, .. } = &mut d.entry
                {
                    *diff_amount = Some(diff);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
pub fn validate(s: &mut PluginState, cancel: &Cancel) -> Result<(), Failure> {
    validate_partial(s, cancel, &[])
}
pub(crate) fn validate_partial(
    s: &mut PluginState,
    cancel: &Cancel,
    partial: &[superbean_booking::Unresolved],
) -> Result<(), Failure> {
    s.diagnostics
        .extend(validation_groups(s, cancel, partial)?.into_iter().flatten());
    Ok(())
}

/// Run the standard validators and preserve their seven diagnostic groups.
pub fn validation_groups(
    s: &PluginState,
    cancel: &Cancel,
    partial: &[superbean_booking::Unresolved],
) -> Result<[Vec<Diagnostic>; 7], Failure> {
    let mut opened = BTreeSet::new();
    let mut closed = BTreeSet::new();
    let constraints: BTreeMap<_, _> = s
        .entries
        .iter()
        .filter_map(|d| match &d.entry {
            Entry::Open {
                account,
                currencies: Some(cs),
                ..
            } => Some((account, cs.iter().collect::<BTreeSet<_>>())),
            _ => None,
        })
        .collect();
    let mut balances = BTreeMap::new();
    let mut commodities = BTreeSet::new();
    let mut groups: [Vec<Diagnostic>; 7] = Default::default();
    for d in &s.entries {
        cancel.check()?;
        let mut emit = |i: usize, msg: String| groups[i].push(entry_error(Validation, d, msg));
        match &d.entry {
            Entry::Open { account, .. } if !opened.insert(account) => {
                emit(0, format!("Duplicate open directive for {account}"))
            }
            Entry::Close { account } => {
                if !closed.insert(account) {
                    emit(0, format!("Duplicate close directive for {account}"))
                } else if !opened.contains(account) {
                    emit(0, format!("Unopened account {account} is being closed"))
                }
            }
            Entry::Balance {
                account, amount, ..
            } => {
                let first = balances
                    .entry((account, &amount.currency, d.date))
                    .or_insert(&amount.number);
                if *first != &amount.number {
                    emit(
                        3,
                        "Duplicate balance assertion with different amounts".into(),
                    )
                }
            }
            Entry::Commodity { currency } if !commodities.insert(currency) => emit(
                4,
                format!("Duplicate commodity directives for '{currency}'"),
            ),
            Entry::Document { filename, .. } if !filename.starts_with('/') => {
                emit(5, "Invalid relative path for entry".into())
            }
            Entry::Transaction(tx) => {
                if !constraints.is_empty() {
                    for p in &tx.postings {
                        if constraints
                            .get(&p.account)
                            .is_some_and(|cs| !cs.contains(&p.units.currency))
                        {
                            emit(
                                2,
                                format!(
                                    "Invalid currency {} for account '{}'",
                                    p.units.currency, p.account
                                ),
                            )
                        }
                    }
                }
                let residual = superbean_booking::residual(&tx.postings)?;
                if !residual.is_empty()
                    && !check_balance(&tx.postings, &booked_tolerances(tx, &s.options)?)?
                {
                    let amounts = residual
                        .iter()
                        .rev()
                        .map(|(currency, number)| format!("{number} {currency}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    emit(6, format!("Transaction does not balance: ({amounts})"));
                }
            }
            _ => {}
        }
    }
    let mut partial_accounts = std::collections::HashMap::<_, Vec<_>>::new();
    for p in partial {
        partial_accounts
            .entry(&p.transaction)
            .or_default()
            .push(&p.posting.account);
    }
    let mut active = BTreeSet::new();
    let mut past = BTreeSet::new();
    for d in &s.entries {
        cancel.check()?;
        match &d.entry {
            Entry::Open { account, .. } => {
                active.insert(account);
            }
            Entry::Close { account } => {
                if active.remove(account) {
                    past.insert(account);
                }
            }
            _ => {
                let allow_closed = matches!(
                    d.entry,
                    Entry::Balance { .. } | Entry::Note { .. } | Entry::Document { .. }
                );
                let mut reported = BTreeSet::new();
                let mut refs = accounts(d);
                if matches!(d.entry, Entry::Transaction(_))
                    && let Some(accounts) = partial_accounts.get(&d.source)
                {
                    #[cfg(test)]
                    WORK.set(WORK.get() + accounts.len());
                    refs.extend_from_slice(accounts);
                }
                for a in refs {
                    if !(active.contains(a) || allow_closed && past.contains(a))
                        && reported.insert(a)
                    {
                        let kind = if opened.contains(a) {
                            "inactive"
                        } else {
                            "unknown"
                        };
                        groups[1].push(entry_error(
                            Validation,
                            d,
                            format!("Invalid reference to {kind} account '{a}'"),
                        ));
                    }
                }
            }
        }
    }
    Ok(groups)
}

fn booked_tolerances(tx: &Transaction, o: &Options) -> Result<Tolerances, DecimalError> {
    use Field::Known;
    let amount = |a: &Amount| ParsedAmount {
        number: Known(a.number.clone()),
        currency: Known(a.currency.clone()),
    };
    let ps: Vec<_> = tx
        .postings
        .iter()
        .map(|p| ParsedPosting {
            account: p.account.clone(),
            units: Known(amount(&p.units)),
            cost: p.cost.as_ref().map(|c| CostSpec {
                number_per: Known(c.number.clone()),
                number_total: None,
                currency: Known(c.currency.clone()),
                date: c.date,
                label: c.label.clone(),
                merge: false,
            }),
            price: p.price.as_ref().map(|a| PriceSpec::Unit(amount(a))),
            flag: p.flag,
            source: None,
            span: Span { start: 0, end: 0 },
            meta: p.meta.clone(),
        })
        .collect();
    superbean_booking::infer_tolerances(&ps, o)
}

pub(crate) fn discard_plugin_metadata(entries: &mut [Directive], diagnostics: &mut [Diagnostic]) {
    for entry in entries {
        entry.discard_metadata();
    }
    for diagnostic in diagnostics {
        match &mut diagnostic.entry {
            Some(RelatedEntry::Parsed(entry)) => entry.discard_metadata(),
            Some(RelatedEntry::Booked(entry)) => entry.discard_metadata(),
            None => {}
        }
    }
}

/// Apply the pipeline's account policy and attach the opposite side of a
/// mixed-cost diagnostic. Both the loader and the Python API call this.
pub fn apply_plugin(
    plugin: plugins::Native,
    module: &str,
    entries: Vec<Directive>,
    options: &mut Options,
    config: Option<&str>,
) -> plugins::Output {
    apply_plugin_partial(plugin, module, entries, options, config, &[])
}

pub(crate) fn apply_plugin_partial(
    plugin: plugins::Native,
    module: &str,
    entries: Vec<Directive>,
    options: &mut Options,
    config: Option<&str>,
    unresolved: &[superbean_booking::Unresolved],
) -> plugins::Output {
    let count = entries.len();
    let (mut entries, mut errors) = match module {
        "beancount.plugins.auto_accounts" if !unresolved.is_empty() => {
            plugins::auto_accounts::run_partial(entries, config, unresolved)
        }
        "beancount.plugins.auto" if !unresolved.is_empty() => {
            plugins::auto::run_partial(entries, options, config, unresolved)
        }
        _ => plugin.run(entries, options, config),
    }?;
    if let Err((source, reason)) = superbean_plugin::check_plugin_output(&entries, &errors, options)
    {
        discard_plugin_metadata(&mut entries, &mut errors);
        return Err(match source {
            Some(source) => format!("{module}: {}:{}: {reason}", source.filename, source.line),
            None => format!("{module}: {reason}"),
        });
    }
    if matches!(
        module,
        "beancount.plugins.check_drained" | "beancount.plugins.pedantic"
    ) {
        let roots = [
            options.name_assets.as_str(),
            options.name_liabilities.as_str(),
            options.name_equity.as_str(),
        ];
        let mut index = 0;
        entries.retain(|entry| {
            index += 1;
            index <= count || !matches!(&entry.entry, Entry::Balance{account,..} if !roots.contains(&account.root()))
        });
    }
    if errors.iter().any(|e| e.class() == "CoherentCostError") {
        let mut costed = BTreeMap::new();
        let mut plain = BTreeSet::new();
        for entry in &entries {
            if let Entry::Transaction(tx) = &entry.entry {
                for p in &tx.postings {
                    if p.cost.is_some() {
                        costed.entry(&p.units.currency).or_insert(entry);
                    } else {
                        plain.insert(&p.units.currency);
                    }
                }
            }
        }
        let examples = costed
            .into_iter()
            .filter(|(symbol, _)| plain.contains(symbol));
        for (error, (_, example)) in errors
            .iter_mut()
            .filter(|e| e.class() == "CoherentCostError")
            .zip(examples)
        {
            error.entry = Some(RelatedEntry::Booked(Box::new(example.clone())));
        }
    }
    Ok((entries, errors))
}

#[cfg(test)]
thread_local! {static WORK:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
#[test]
fn safe_9_partial_validation_and_balances_are_indexed() {
    let ledger =
        "2000-01-01 * \"missing\"\n  Assets:A ABC {{10 USD}}\n  Equity:B -10 USD\n".repeat(100);
    WORK.set(0);
    let snapshot = load_string(&ledger).unwrap();
    assert_eq!(snapshot.unresolved().len(), 100);
    assert!(WORK.get() <= 300, "{} visits", WORK.get());
    let checked = load_string(&(ledger + "2000-01-02 balance Assets:A 0 ABC\n")).unwrap();
    assert!(
        checked
            .errors()
            .iter()
            .any(|e| e.message == "Cannot check balance with missing units")
    );
}
#[test]
fn safe_9_pad_isolates_currencies() {
    let mut text = String::from(
        "2000-01-01 open Assets:A\n2000-01-01 open Equity:B\n2000-01-02 pad Assets:A Equity:B\n",
    );
    for i in 0..100 {
        text.push_str(&format!("2000-01-03 balance Assets:A 1 CC{i}X\n"));
    }
    WORK.set(0);
    let snapshot = load_string(&text).unwrap();
    assert!(
        snapshot.errors().is_empty(),
        "{:?}",
        snapshot.errors().first()
    );
    assert_eq!(snapshot.entries().len(), 203);
    assert!(WORK.get() <= 100, "{} visits", WORK.get());
}
