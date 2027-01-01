use super::*;
pub type Tolerances = ToleranceMap;

fn bound<'a>(map: &'a Tolerances, c: &Currency) -> Option<&'a Decimal> {
    map.get(c).or_else(|| map.get(&Currency::from("*")))
}
fn combine(map: &mut Tolerances, c: Currency, n: Decimal, precise: bool) {
    if map
        .get(&c)
        .is_none_or(|old| if precise { old > &n } else { old < &n })
    {
        map.insert(c, n);
    }
}
fn marked(meta: &Option<Metadata>, key: &str) -> bool {
    meta.as_ref()
        .is_some_and(|m| m.iter().any(|(k, v)| k == key && *v == Value::Bool(true)))
}
pub fn infer_tolerances(
    ps: &[ParsedPosting],
    options: &Options,
) -> Result<Tolerances, DecimalError> {
    infer(ps, options, false)
}
pub(super) fn infer(
    ps: &[ParsedPosting],
    options: &Options,
    precise: bool,
) -> Result<Tolerances, DecimalError> {
    let mut result = Tolerances::new();
    let defaults = &options.inferred_tolerance_default;
    if !defaults.is_empty() {
        let mut used = BTreeSet::new();
        for p in ps {
            used.extend(
                [
                    known(&p.units).and_then(|a| known(&a.currency)),
                    p.cost.as_ref().and_then(|a| known(&a.currency)),
                    quote(p).and_then(|a| known(&a.currency)),
                ]
                .into_iter()
                .flatten(),
            );
        }
        for (c, v) in defaults {
            if c.as_str() == "*" || used.contains(c) {
                result.insert(c.clone(), v.clone());
            }
        }
    }
    let mut sums = Tolerances::new();
    static CAP: std::sync::LazyLock<Decimal> =
        std::sync::LazyLock::new(|| "0.5".parse().expect("literal"));
    for p in ps {
        if marked(&p.meta, "__automatic__") {
            continue;
        }
        let Known(ParsedAmount {
            number: Known(n),
            currency,
        }) = &p.units
        else {
            continue;
        };
        if n.exponent() >= 0 {
            continue;
        }
        let tol = n.quantum().mul(&options.tolerance_multiplier)?;
        let symbol = |c: &Field<Currency>| {
            known(c)
                .cloned()
                .unwrap_or_else(|| "<class 'beancount.core.number.MISSING'>".into())
        };
        combine(&mut result, symbol(currency), tol.clone(), precise);
        if !options.infer_tolerance_from_cost {
            continue;
        }
        let mut contribute = |c: &Field<Currency>, amount: Decimal| -> Result<(), DecimalError> {
            let sum = sums.entry(symbol(c)).or_insert_with(zero);
            *sum = sum.add(&amount)?;
            Ok(())
        };
        if let Some(cost) = &p.cost {
            let mut value = CAP.clone();
            for x in std::iter::once(&cost.number_per)
                .chain(&cost.number_total)
                .filter_map(known)
            {
                value = tol.mul(x)?.min(value);
            }
            contribute(&cost.currency, value)?;
        }
        if let Some(q) = quote(p)
            && let Known(x) = &q.number
        {
            contribute(&q.currency, tol.mul(x)?.min(CAP.clone()))?;
        }
    }
    for (c, n) in sums {
        combine(&mut result, c, n, precise)
    }
    Ok(result)
}
pub(crate) fn quantize(n: Decimal, c: &Currency, t: &Tolerances) -> Result<Decimal, DecimalError> {
    if let Some(v) = bound(t, c)
        && !v.is_zero()
    {
        let quantum = v.add(v)?.normalize()?;
        if quantum.precision() <= 4 {
            return n.quantize(&quantum);
        }
    }
    Ok(n)
}
pub fn residual(ps: &[Posting]) -> Result<BTreeMap<Currency, Decimal>, DecimalError> {
    let mut result = BTreeMap::new();
    for p in ps {
        if marked(&p.meta, "__residual__") {
            continue;
        }
        let a = prices::weight(p)?;
        let n = result.entry(a.currency).or_insert_with(zero);
        *n = n.add(&a.number)?;
    }
    result.retain(|_, n| !n.is_zero());
    Ok(result)
}
pub fn check_balance(ps: &[Posting], t: &Tolerances) -> Result<bool, DecimalError> {
    for (c, n) in residual(ps)? {
        let abs = n.abs()?;
        if bound(t, &c).is_none_or(|v| &abs > v) {
            return Ok(false);
        }
    }
    Ok(true)
}
