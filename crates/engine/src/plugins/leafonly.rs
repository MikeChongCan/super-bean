use super::Output;
use superbean_types::*;

use std::collections::{BTreeMap, BTreeSet};
use superbean_booking::realization::postings_by_account;

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("leafonly takes no configuration".into());
    }

    let accounts = postings_by_account(&entries);
    let mut parents = BTreeSet::new();
    for account in accounts.keys() {
        let mut parent = account.parent();
        while let Some(account) = parent {
            parent = account.parent();
            if !parents.insert(account) {
                break;
            }
        }
    }
    let mut opens = BTreeMap::new();
    for directive in &entries {
        if let Entry::Open { account, .. } = &directive.entry {
            opens.entry(account).or_insert(directive);
        }
    }
    let errors = parents
        .into_iter()
        .filter(|account| {
            accounts.get(account).is_some_and(|activity| {
                activity.iter().any(|item| {
                    !matches!(
                        item.directive.entry,
                        Entry::Open { .. } | Entry::Balance { .. }
                    )
                })
            })
        })
        .map(|account| {
            let open = opens.get(&account).copied();
            Diagnostic {
                code: ErrorCode::PluginCheck,
                plugin_class: Some("LeafOnlyError".into()),
                severity: Severity::Error,
                source: open.map_or_else(|| Source::plugin("<leafonly>", 0), |d| d.source.clone()),
                message: format!("Non-leaf account '{account}' has postings on it"),
                entry: open.map(|d| RelatedEntry::Booked(Box::new(d.clone()))),
            }
        })
        .collect();
    Ok((entries, errors))
}

#[test]
fn plug_12_leafonly_matches_baseline_class_and_line() {
    let good = include_bytes!("../../../../tests/ledgers/plugins/PLUG-12-good.bean");
    let bad = include_bytes!("../../../../tests/ledgers/plugins/PLUG-12-bad.bean");
    super::shared::check_scenarios(run, good, bad, &[("LeafOnlyError", 2)]);
}
