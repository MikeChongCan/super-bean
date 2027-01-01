use super::Output;
use superbean_types::*;

use std::collections::BTreeMap;
use superbean_booking::realization::postings_by_account;

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("nounused takes no configuration".into());
    }

    let accounts = postings_by_account(&entries);
    let mut opens = BTreeMap::new();
    let mut order = Vec::new();
    for directive in &entries {
        if let Entry::Open { account, .. } = &directive.entry
            && opens.insert(account, directive).is_none()
        {
            order.push(account);
        }
    }
    let errors = order
        .into_iter()
        .filter(|account| {
            accounts[*account].iter().all(|item| {
                matches!(
                    item.directive.entry,
                    Entry::Open { .. } | Entry::Custom { .. }
                )
            })
        })
        .map(|account| {
            let directive = opens[account];
            Diagnostic {
                code: ErrorCode::PluginCheck,
                plugin_class: Some("UnusedAccountError".into()),
                severity: Severity::Error,
                source: directive.source.clone(),
                message: format!("Unused account '{account}'"),
                entry: Some(RelatedEntry::Booked(Box::new(directive.clone()))),
            }
        })
        .collect();
    Ok((entries, errors))
}

#[test]
fn plug_14_nounused_matches_baseline_class_and_line() {
    let good = include_bytes!("../../../../tests/ledgers/plugins/PLUG-14-good.bean");
    let bad = include_bytes!("../../../../tests/ledgers/plugins/PLUG-14-bad.bean");
    super::shared::check_scenarios(
        run,
        good,
        bad,
        &[("UnusedAccountError", 2), ("UnusedAccountError", 3)],
    );
}
