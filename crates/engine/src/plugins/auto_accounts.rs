use super::*;
pub fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    run_partial(entries, config, &[])
}

pub(crate) fn run_partial(
    mut entries: Vec<Directive>,
    config: Option<&str>,
    unresolved: &[superbean_booking::Unresolved],
) -> Output {
    if config.is_some() {
        return Err("auto_accounts takes no configuration".into());
    }
    let mut dates = BTreeMap::new();
    let mut opened = BTreeSet::new();
    for (d, accounts) in crate::ops::directive_accounts(&entries, unresolved) {
        if let Entry::Open { account, .. } = &d.entry {
            opened.insert(account.clone());
        }
        for account in accounts {
            dates.entry(account.clone()).or_insert(d.date);
        }
    }
    let original = entries.len();
    for (line, (account, date)) in dates.into_iter().enumerate() {
        if !opened.contains(&account) {
            entries.push(Directive {
                source: Source::plugin("<auto_accounts>", line as i64),
                span: None,
                meta: Metadata::default(),
                date,
                entry: Entry::Open {
                    account,
                    currencies: None,
                    booking: None,
                },
            });
        }
    }
    entries.rotate_left(original);
    entries.sort_by_key(Directive::sort_key);
    Ok((entries, vec![]))
}
