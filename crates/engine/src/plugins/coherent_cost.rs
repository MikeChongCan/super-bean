use super::Output;
use std::collections::{BTreeMap, BTreeSet};
use superbean_types::*;

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("coherent_cost takes no configuration".into());
    }
    let mut with_cost = BTreeSet::new();
    let mut without_cost = BTreeMap::new();
    for directive in &entries {
        if let Entry::Transaction(tx) = &directive.entry {
            for posting in &tx.postings {
                if posting.cost.is_some() {
                    with_cost.insert(&posting.units.currency);
                } else {
                    without_cost
                        .entry(&posting.units.currency)
                        .or_insert(directive);
                }
            }
        }
    }
    let errors = with_cost
        .into_iter()
        .filter_map(|currency| {
            let directive = without_cost.get(currency)?;
            Some(Diagnostic {
                code: ErrorCode::PluginCheck,
                plugin_class: Some("CoherentCostError".into()),
                severity: Severity::Error,
                source: directive.source.clone(),
                message: format!("Currency '{currency}' is used both with and without cost"),
                entry: Some(RelatedEntry::Booked(Box::new((*directive).clone()))),
            })
        })
        .collect();
    Ok((entries, errors))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plug_8_mixing_postings_with_and_without_cost_is_an_error() {
        let config = None;
        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-8-bad.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_entries, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert_eq!(errors[0].class(), "CoherentCostError");
        assert_eq!(errors[0].source.line, 10);

        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-8-good.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_clean, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert!(errors.is_empty());
    }
}
