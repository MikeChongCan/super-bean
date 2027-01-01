use super::*;
pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("implicit_prices takes no configuration".into());
    }
    let mut inventory = BTreeMap::<Account, Inventory>::new();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for d in entries {
        out.push(d);
        let d = out.last().unwrap();
        let Entry::Transaction(t) = &d.entry else {
            continue;
        };
        let mut prices = vec![];
        for p in &t.postings {
            let (_, change) = inventory
                .entry(p.account.clone())
                .or_default()
                .add_amount(p.units.clone(), p.cost.clone())
                .map_err(|e| e.to_string())?;
            let (amount, origin) = if let Some(price) = &p.price {
                (price.clone(), "from_price")
            } else if let Some(cost) = &p.cost
                && change != MatchResult::Reduced
            {
                (
                    Amount {
                        currency: cost.currency.clone(),
                        number: cost.number.clone(),
                    },
                    "from_cost",
                )
            } else {
                continue;
            };
            let currency = p.units.currency.clone();
            if !seen.insert((
                d.date,
                currency.clone(),
                amount.currency.clone(),
                amount.number.clone(),
            )) {
                continue;
            }
            let meta = Metadata::try_from(vec![(
                "__implicit_prices__".into(),
                Value::String(origin.into()),
            )])?;
            prices.push(Directive {
                source: d.source.clone(),
                span: None,
                date: d.date,
                meta,
                entry: Entry::Price { currency, amount },
            });
        }
        out.extend(prices);
    }
    Ok((out, vec![]))
}
