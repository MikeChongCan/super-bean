use super::{
    Output,
    shared::{truthy, zero_balance},
};
use superbean_types::*;

pub(super) fn run(mut entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("check_closing takes no configuration".into());
    }
    let mut balances = Vec::new();
    for directive in &mut entries {
        if let Entry::Transaction(tx) = &mut directive.entry {
            for posting in &mut tx.postings {
                let Some(meta) = &mut posting.meta else {
                    continue;
                };
                if meta
                    .iter()
                    .any(|(key, value)| key == "closing" && truthy(value))
                {
                    balances.push(zero_balance(
                        Source::plugin("<check_closing>", 0),
                        Metadata::default(),
                        directive.date,
                        &posting.account,
                        &posting.units.currency,
                    )?);
                    *meta = Metadata::try_from(
                        meta.iter()
                            .filter(|&(key, _)| key != "closing")
                            .map(|(key, value)| (key.to_owned(), value.clone()))
                            .collect::<Vec<_>>(),
                    )?;
                }
            }
        }
    }
    entries.extend(balances);
    Ok((entries, vec![]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plug_4_truthy_closing_adds_a_next_day_zero_balance() {
        let config = None;
        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-4-bad.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (entries, _errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert!(
            matches!(&entries.last().unwrap().entry, Entry::Balance { amount, .. } if amount.number.is_zero())
        );
        assert_eq!(
            entries.last().unwrap().source.filename.as_ref(),
            "<check_closing>"
        );

        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-4-good.bean"),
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
}
