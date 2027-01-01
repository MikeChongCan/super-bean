use super::Output;
use superbean_types::*;

use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Observations<'a> {
    seen: BTreeMap<&'a Account, (BTreeSet<&'a Currency>, &'a Directive)>,
    order: Vec<&'a Account>,
}

impl<'a> Observations<'a> {
    fn add(&mut self, account: &'a Account, currency: &'a Currency, directive: &'a Directive) {
        let (currencies, last) = self.seen.entry(account).or_insert_with(|| {
            self.order.push(account);
            (BTreeSet::new(), directive)
        });
        currencies.insert(currency);
        *last = directive;
    }

    fn diagnostics(self, kind: &str) -> impl Iterator<Item = Diagnostic> {
        self.order.into_iter().filter_map(move |account| {
            let (currencies, directive) = &self.seen[account];
            if currencies.len() < 2 {
                return None;
            }
            let currencies = currencies
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(",");
            Some(Diagnostic {
                code: ErrorCode::PluginCheck,
                plugin_class: Some("OneCommodityError".into()),
                severity: Severity::Error,
                source: directive.source.clone(),
                message: format!("More than one {kind} in account '{account}': {currencies}"),
                entry: None,
            })
        })
    }
}

use super::shared::{AccountRegex, truthy};
pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    let filter = config.map(AccountRegex::new).transpose()?;
    let mut skipped = BTreeSet::new();
    for entry in &entries {
        if let Entry::Open {
            account,
            currencies,
            ..
        } = &entry.entry
            && (currencies.as_ref().is_some_and(|items| items.len() > 1)
                || entry
                    .meta
                    .iter()
                    .any(|(key, value)| key == "onecommodity" && !truthy(value)))
        {
            skipped.insert(account);
        }
    }

    let check = |account: &Account| -> Result<bool, String> {
        if skipped.contains(account) {
            return Ok(false);
        }
        filter
            .as_ref()
            .map_or(Ok(true), |f| f.is_match(account.as_str()))
    };
    let mut units = Observations::default();
    let mut costs = Observations::default();
    for entry in &entries {
        match &entry.entry {
            Entry::Transaction(tx) => {
                for posting in &tx.postings {
                    if check(&posting.account)? {
                        units.add(&posting.account, &posting.units.currency, entry);
                        if let Some(cost) = &posting.cost {
                            costs.add(&posting.account, &cost.currency, entry);
                        }
                    }
                }
            }
            Entry::Balance {
                account, amount, ..
            } if check(account)? => {
                units.add(account, &amount.currency, entry);
            }
            _ => {}
        }
    }
    let errors = units
        .diagnostics("currency")
        .chain(costs.diagnostics("cost currency"))
        .collect();
    Ok((entries, errors))
}

#[test]
fn plug_15_onecommodity_matches_baseline_class_and_line() {
    let good = include_bytes!("../../../../tests/ledgers/plugins/PLUG-15-good.bean");
    let bad = include_bytes!("../../../../tests/ledgers/plugins/PLUG-15-bad.bean");
    super::shared::check_scenarios(
        run,
        good,
        bad,
        &[("OneCommodityError", 7), ("OneCommodityError", 7)],
    );
}

#[test]
fn plug_15_onecommodity_reports_in_first_observed_account_order() {
    let bad = b"2000-01-01 balance Assets:A 0 USD
2000-01-02 balance Assets:B 0 USD
2000-01-03 balance Assets:B 0 EUR
2000-01-04 balance Assets:A 0 EUR
";
    super::shared::check_scenarios(
        run,
        b"",
        bad,
        &[("OneCommodityError", 4), ("OneCommodityError", 3)],
    );
}

#[test]
fn plug_15_onecommodity_regex_checks_account_prefix() {
    let excluded = AccountRegex::new("Assets:(?!A$)").unwrap();
    assert!(!excluded.is_match("Assets:A").unwrap());
    assert!(excluded.is_match("Assets:B").unwrap());
    let included = AccountRegex::new("Assets:(?=A$)").unwrap();
    assert!(included.is_match("Assets:A").unwrap());
    assert!(!included.is_match("Assets:B").unwrap());
    assert!(
        AccountRegex::new("(?i:assets):A$")
            .unwrap()
            .is_match("Assets:A")
            .unwrap()
    );
    assert!(
        AccountRegex::new("[AB]$")
            .unwrap()
            .is_search("Assets:B")
            .unwrap()
    );
    assert!(AccountRegex::new("Assets:A{3,2}").is_err());
}
