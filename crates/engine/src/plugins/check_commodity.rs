use super::Output;
use super::shared::AccountRegex;
use super::shared::{Literal, config_error, parse_config};
use std::collections::{BTreeMap, BTreeSet};
use superbean_types::*;

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    let mut errors = Vec::new();
    let mut exemptions = Vec::new();
    if let Some(config) = config.filter(|config| !config.is_empty()) {
        let Literal::Dict(patterns) = parse_config(config)? else {
            return Ok((entries, vec![config_error("check_commodity")]));
        };
        for (account, currency) in patterns {
            let (Literal::String(account), Literal::String(currency)) = (account, currency) else {
                return Err("check_commodity patterns must be strings".into());
            };
            match (AccountRegex::new(&account), AccountRegex::new(&currency)) {
                (Ok(account), Ok(currency)) => exemptions.push((account, currency)),
                (Err(e), _) | (_, Err(e)) if e.starts_with("RegexLimitError") => return Err(e),
                _ => errors.push(diagnostic(format!(
                    "Invalid regexp: '{currency}' for {account}"
                ))),
            }
        }
    }

    let mut declared = BTreeSet::new();
    let mut accounts = BTreeMap::<&Account, BTreeSet<&Currency>>::new();
    let mut prices = BTreeSet::new();
    for directive in &entries {
        match &directive.entry {
            Entry::Commodity { currency } => {
                declared.insert(currency);
            }
            Entry::Open {
                account,
                currencies: Some(currencies),
                ..
            } => {
                accounts.entry(account).or_default().extend(currencies);
            }
            Entry::Balance {
                account, amount, ..
            } => {
                accounts
                    .entry(account)
                    .or_default()
                    .insert(&amount.currency);
            }
            Entry::Price { currency, amount } => {
                prices.extend([currency, &amount.currency]);
            }
            Entry::Transaction(tx) => {
                for posting in &tx.postings {
                    let used = accounts.entry(&posting.account).or_default();
                    used.insert(&posting.units.currency);
                    if let Some(cost) = &posting.cost {
                        used.insert(&cost.currency);
                    }
                    if let Some(price) = &posting.price {
                        used.insert(&price.currency);
                    }
                }
            }
            _ => {}
        }
    }
    let mut seen = BTreeSet::new();
    let mut reported = declared;
    for (account, currencies) in accounts {
        'currency: for currency in currencies {
            seen.insert(currency);
            for (acc, curr) in &exemptions {
                if acc.is_search(account.as_str())? && curr.is_match(currency.as_str())? {
                    continue 'currency;
                }
            }
            if reported.insert(currency) {
                errors.push(missing(currency, account.as_str()));
            }
        }
    }
    for currency in prices {
        if !seen.contains(currency) && reported.insert(currency) {
            errors.push(missing(currency, "Price Directive Context"));
        }
    }
    Ok((entries, errors))
}

fn missing(currency: &Currency, context: &str) -> Diagnostic {
    diagnostic(format!(
        "Missing Commodity directive for '{currency}' in '{context}'"
    ))
}

fn diagnostic(message: String) -> Diagnostic {
    Diagnostic {
        code: ErrorCode::PluginCheck,
        plugin_class: Some("CheckCommodityError".into()),
        severity: Severity::Error,
        source: Source::plugin("<check_commodity>", 0),
        message,
        entry: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plug_5_missing_declaration_reports_a_plugin_error() {
        let config = None;
        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-5-bad.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_entries, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert_eq!(errors[0].class(), "CheckCommodityError");
        assert_eq!(errors[0].source.line, 0);

        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-5-good.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_clean, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert!(errors.is_empty());
    }
}
