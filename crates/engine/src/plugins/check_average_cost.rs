use super::{
    Output,
    shared::{Literal, binary64_decimal, parse_config},
};
use std::collections::{BTreeMap, BTreeSet};
use superbean_types::*;

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    let config = config
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or("0.01");
    let Literal::Float(tolerance) = parse_config(config)? else {
        return Err("invalid check_average_cost configuration: must be a float".into());
    };
    let one: Decimal = "1".parse().unwrap();
    let lower = one
        .sub(&tolerance)
        .and_then(|bound| binary64_decimal(&bound))
        .map_err(|error| error.to_string())?;
    let upper = one
        .add(&tolerance)
        .and_then(|bound| binary64_decimal(&bound))
        .map_err(|error| error.to_string())?;
    let mut accounts = BTreeSet::new();
    let mut basis = BTreeMap::new();
    let mut errors = Vec::new();
    for directive in &entries {
        match &directive.entry {
            Entry::Open {
                account,
                booking: Some(Booking::None),
                ..
            } => {
                accounts.insert(account);
            }
            Entry::Transaction(tx) => {
                for posting in &tx.postings {
                    if !accounts.contains(&posting.account) {
                        continue;
                    }
                    let key = (
                        &posting.account,
                        &posting.units.currency,
                        posting.cost.as_ref().map(|cost| &cost.currency),
                    );
                    let number = &posting.units.number;
                    let (units, total) = basis.entry(key).or_insert_with(|| {
                        let zero: Decimal = "0".parse().unwrap();
                        (zero.clone(), zero)
                    });
                    if number.is_signed() && !number.is_zero() && !units.is_zero() {
                        let cost = posting
                            .cost
                            .as_ref()
                            .ok_or("cannot check the average of a costless reduction")?;
                        let average = total.div(units).map_err(|error| error.to_string())?;
                        if cost.number < average.mul(&lower).map_err(|error| error.to_string())?
                            || cost.number
                                > average.mul(&upper).map_err(|error| error.to_string())?
                        {
                            errors.push(Diagnostic {
                                code: ErrorCode::PluginCheck,
                                plugin_class: Some("MatchBasisError".into()),
                                severity: Severity::Error,
                                source: directive.source.clone(),
                                message: format!(
                                    "Cost basis on reducing posting is too far from the average cost ({} vs. {average})",
                                    cost.number
                                ),
                                entry: Some(RelatedEntry::Booked(Box::new(directive.clone()))),
                            });
                        }
                    }
                    *units = units.add(number).map_err(|error| error.to_string())?;
                    if let Some(cost) = &posting.cost {
                        *total = number
                            .mul(&cost.number)
                            .and_then(|weight| total.add(&weight))
                            .map_err(|error| error.to_string())?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok((entries, errors))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plug_3_weighted_average_flags_a_reduction_outside_tolerance() {
        let config = None;
        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-3-bad.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_entries, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert_eq!(errors[0].class(), "MatchBasisError");
        assert_eq!(errors[0].source.line, 10);

        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-3-good.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_clean, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert!(errors.is_empty());
    }
    #[test]
    fn plug_3_preserves_the_cost_of_unmatched_lots_at_zero_units() {
        let ledger = b"2000-01-01 open Assets:A \"NONE\"\n2000-01-01 open Equity:B\n\
2000-01-02 * \"purchase\"\n  Assets:A 2 ABC {1 USD}\n  Equity:B\n\
2000-01-03 * \"sale\"\n  Assets:A -2 ABC {2 USD}\n  Equity:B\n\
2000-01-04 * \"purchase\"\n  Assets:A 1 ABC {3 USD}\n  Equity:B\n\
2000-01-05 * \"sale\"\n  Assets:A -1 ABC {1 USD}\n  Equity:B\n";
        let parsed = superbean_syntax::parse("case.bean", ledger, Default::default());
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_, errors) = run(booked.directives, &mut Options::default(), None).unwrap();
        assert_eq!(
            errors
                .iter()
                .map(|error| error.source.line)
                .collect::<Vec<_>>(),
            [6]
        );
    }

    #[test]
    fn plug_3_costless_reductions_with_existing_units_fail_the_plugin() {
        let ledger = b"2000-01-01 open Assets:A \"NONE\"\n2000-01-01 open Equity:B\n\
2000-01-02 * \"purchase\"\n  Assets:A 2 ABC\n  Equity:B\n\
2000-01-03 * \"sale\"\n  Assets:A -1 ABC\n  Equity:B\n";
        let parsed = superbean_syntax::parse("case.bean", ledger, Default::default());
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        assert!(run(booked.directives, &mut Options::default(), None).is_err());
    }

    #[test]
    fn plug_3_only_accepts_fractional_number_literals_as_tolerance() {
        let mut options = Options::default();
        assert!(run(vec![], &mut options, Some("0.0")).is_ok());
        assert!(run(vec![], &mut options, Some("2")).is_err());
    }
}
