use super::Output;
use std::collections::{BTreeMap, BTreeSet};
use superbean_types::*;

pub(super) fn run(mut entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("check_drained takes no configuration".into());
    }
    let mut currencies = BTreeMap::<_, BTreeSet<_>>::new();
    let mut existing = BTreeSet::new();
    let mut balances = Vec::new();
    for directive in &entries {
        match &directive.entry {
            Entry::Open {
                account,
                currencies: Some(allowed),
                ..
            } => {
                currencies.entry(account).or_default().extend(allowed);
            }
            Entry::Transaction(tx) => {
                for posting in &tx.postings {
                    currencies
                        .entry(&posting.account)
                        .or_default()
                        .insert(&posting.units.currency);
                }
            }
            Entry::Balance {
                account, amount, ..
            } => {
                existing.insert((directive.date, account, &amount.currency));
            }
            Entry::Close { account } => {
                for currency in currencies.get(account).into_iter().flatten() {
                    if existing.contains(&(directive.date, account, currency)) {
                        continue;
                    }
                    balances.push(zero_balance(
                        directive.source.clone(),
                        directive.meta.clone(),
                        directive.date,
                        account,
                        currency,
                    )?);
                }
            }
            _ => {}
        }
    }
    entries.extend(balances);
    Ok((entries, vec![]))
}

use super::shared::zero_balance;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plug_6_close_adds_a_next_day_zero_balance() {
        let config = None;
        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-6-bad.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (entries, _errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert!(
            matches!(&entries.last().unwrap().entry, Entry::Balance { amount, .. } if amount.number.is_zero())
        );
        assert_eq!(entries.last().unwrap().source.line, 7);

        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-6-good.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (clean, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert!(errors.is_empty());
        assert!(
            !clean
                .iter()
                .any(|entry| matches!(entry.entry, Entry::Balance { .. }))
        );
    }
    #[test]
    fn plug_6_uses_the_assertion_from_check_closing_on_the_close_date() {
        let ledger = b"2000-01-01 open Assets:A\n2000-01-01 open Equity:B\n\
2000-01-02 * \"purchase\"\n  Assets:A 1 USD\n    closing: TRUE\n  Equity:B\n\
2000-01-03 close Assets:A\n";
        let parsed = superbean_syntax::parse("case.bean", ledger, Default::default());
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let mut options = Options::default();
        let (mut entries, _) =
            super::super::check_closing::run(booked.directives, &mut options, None).unwrap();
        entries.sort_by_key(Directive::sort_key);
        let (entries, _) = run(entries, &mut options, None).unwrap();
        assert_eq!(
            entries
                .iter()
                .filter(|entry| matches!(entry.entry, Entry::Balance { .. }))
                .count(),
            1
        );
    }
}
