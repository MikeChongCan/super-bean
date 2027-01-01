use super::*;
use superbean_booking::prices::cost;

fn valid(name: &str) -> bool {
    name.contains(':')
        && name.split(':').enumerate().all(|(i, part)| {
            let mut chars = part.chars();
            chars
                .next()
                .is_some_and(|c| c.is_uppercase() || (i > 0 && c.is_ascii_digit()))
                && chars.all(|c| c.is_alphanumeric() || c == '-')
        })
}
fn convert(
    t: &mut Transaction,
    base: &str,
    accounts: &mut BTreeSet<Account>,
) -> Result<bool, String> {
    if !t.postings.iter().any(|p| p.price.is_some()) {
        return Ok(false);
    }
    let mut groups: Vec<(Amount, Vec<Posting>)> = vec![];
    for p in &t.postings {
        let value = cost(p).map_err(|e| e.to_string())?;
        if let Some((sum, posts)) = groups
            .iter_mut()
            .find(|(s, _)| s.currency == value.currency)
        {
            sum.number = sum.number.add(&value.number).map_err(|e| e.to_string())?;
            posts.push(p.clone());
        } else {
            groups.push((value, vec![p.clone()]))
        }
    }
    if groups.len() < 2 {
        return Ok(false);
    }
    t.postings.clear();
    for (mut units, mut posts) in groups {
        if !units.number.is_zero() {
            for p in &mut posts {
                p.price = None
            }
            units.number = units.number.neg().map_err(|e| e.to_string())?;
            let account = Account::from(format!("{base}:{}", units.currency));
            accounts.insert(account.clone());
            posts.push(Posting {
                account,
                units,
                cost: None,
                price: None,
                flag: None,
                meta: None,
                source: None,
                span: None,
            });
        }
        t.postings.extend(posts);
    }
    Ok(true)
}
pub(super) fn run(mut entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    let config = config
        .ok_or("currency_accounts requires configuration")?
        .trim();
    let base = if valid(config) {
        config
    } else {
        "Equity:CurrencyAccounts"
    };
    let mut accounts = BTreeSet::new();
    for d in &mut entries {
        if let Entry::Transaction(t) = &mut d.entry
            && convert(t, base, &mut accounts)?
        {
            d.meta
                .insert(
                    MetaSite::Directive,
                    "currency_accounts_processed",
                    Value::Bool(true),
                )
                .map_err(|_| "invalid metadata")?;
        }
    }
    if let Some(date) = entries.first().map(|d| d.date) {
        let mut opens: Vec<_> = accounts
            .into_iter()
            .enumerate()
            .map(|(line, account)| Directive {
                source: Source::plugin("<currency_accounts>", line as i64),
                span: None,
                date,
                meta: Metadata::default(),
                entry: Entry::Open {
                    account,
                    currencies: None,
                    booking: None,
                },
            })
            .collect();
        opens.append(&mut entries);
        entries = opens;
    }
    Ok((entries, vec![]))
}
