use super::Output;
use superbean_types::*;

use std::collections::BTreeMap;

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("unique_prices takes no configuration".into());
    }

    let mut indices = BTreeMap::new();
    let mut groups = Vec::new();
    for entry in &entries {
        if let Entry::Price { currency, amount } = &entry.entry {
            let index = *indices
                .entry((entry.date, currency, &amount.currency))
                .or_insert_with(|| {
                    groups.push((&amount.number, entry, false));
                    groups.len() - 1
                });
            let (first, representative, disagrees) = &mut groups[index];
            if *first == &amount.number {
                *representative = entry;
            } else {
                *disagrees = true;
            }
        }
    }
    let errors = groups
        .into_iter()
        .filter(|(_, _, disagrees)| *disagrees)
        .map(|(_, entry, _)| Diagnostic {
            code: ErrorCode::PluginCheck,
            plugin_class: Some("UniquePricesError".into()),
            severity: Severity::Error,
            source: entry.source.clone(),
            message: "Disagreeing price entries".into(),
            entry: None,
        })
        .collect();
    Ok((entries, errors))
}

#[test]
fn plug_18_unique_prices_matches_baseline_class_and_line() {
    let good = include_bytes!("../../../../tests/ledgers/plugins/PLUG-18-good.bean");
    let bad = include_bytes!("../../../../tests/ledgers/plugins/PLUG-18-bad.bean");
    super::shared::check_scenarios(run, good, bad, &[("UniquePricesError", 2)]);
}
