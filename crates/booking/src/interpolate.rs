use super::*;
use DecimalError::InvalidOperation;
use lots::Matched;

pub(super) fn per_unit(c: &CostSpec, n: &Decimal) -> Result<Option<Decimal>, DecimalError> {
    let Known(per) = &c.number_per else {
        return Ok(None);
    };
    match &c.number_total {
        None => Ok(Some(per.clone())),
        Some(Missing) => Ok(None),
        Some(Known(total)) => {
            let quantity = n.abs()?;
            Ok(Some(per.mul(&quantity)?.add(total)?.div(&quantity)?))
        }
    }
}
pub(super) fn missing(m: &Matched) -> usize {
    let p = &m.posting;
    let mut count = usize::from(known(&p.units).is_none_or(|u| u.number == Missing));
    if m.lot.is_none()
        && let Some(c) = &p.cost
    {
        count +=
            usize::from(c.number_per == Missing) + usize::from(c.number_total == Some(Missing));
    }
    count + usize::from(quote(p).is_some_and(|q| q.number == Missing))
}

fn resolve(
    m: Matched,
    date: Date,
    target: Option<Decimal>,
    tol: &Tolerances,
) -> Result<Option<Posting>, DecimalError> {
    let mut p = m.posting;
    let Known(ParsedAmount {
        number,
        currency: Known(currency),
    }) = p.units.clone()
    else {
        return Err(InvalidOperation);
    };
    let infer_units = number == Missing;
    let inferred = target.is_some();
    let required = || target.as_ref().ok_or(InvalidOperation);
    let number = match number {
        Known(n) => n,
        Missing => {
            let weight = required()?;
            if weight.is_zero() {
                return Ok(None);
            }
            let n = if let Some(c) = &p.cost {
                let remainder = match &c.number_total {
                    Some(Known(t)) => weight.sub(t)?,
                    _ => weight.clone(),
                };
                remainder.div(known(&c.number_per).ok_or(InvalidOperation)?)?
            } else if let Some(q) = quote(&p) {
                weight.div(known(&q.number).ok_or(InvalidOperation)?)?
            } else {
                weight.clone()
            };
            tolerance::quantize(n, &currency, tol)?
        }
    };
    let cost = if let Some(lot) = m.lot {
        Some(lot)
    } else if let Some(mut c) = p.cost.take() {
        if c.number_per == Missing {
            if number.is_zero() {
                return Ok(None);
            }
            let mut remainder = required()?.clone();
            if let Some(Known(t)) = &c.number_total {
                remainder = remainder.sub(t)?
            }
            c.number_per = Known(remainder.div(&number)?);
        } else if c.number_total == Some(Missing) {
            let per = known(&c.number_per).ok_or(InvalidOperation)?;
            c.number_total = Some(Known(required()?.sub(&per.mul(&number)?)?));
        }
        Some(Cost {
            number: per_unit(&c, &number)?.ok_or(InvalidOperation)?,
            currency: known(&c.currency).ok_or(InvalidOperation)?.clone(),
            date: c.date.or((!infer_units).then_some(date)),
            label: c.label,
        })
    } else {
        None
    };
    let price = if let Some(q) = quote(&p) {
        let n = match &q.number {
            Known(v) => v.clone(),
            Missing => required()?.div(&number)?.abs()?,
        };
        Some(Amount {
            number: n,
            currency: known(&q.currency).ok_or(InvalidOperation)?.clone(),
        })
    } else {
        None
    };
    if inferred {
        p.meta
            .get_or_insert_default()
            .insert(MetaSite::Directive, "__automatic__", Value::Bool(true))
            .unwrap();
    }
    Ok(Some(Posting {
        account: p.account,
        units: Amount { number, currency },
        cost,
        price,
        meta: p.meta,
        source: p.source,
        flag: p.flag,
        span: Some(p.span),
    }))
}

pub(super) fn complete(
    group: Vec<Matched>,
    d: &ParsedDirective,
    tol: &Tolerances,
    errors: &mut Vec<Diagnostic>,
) -> Result<Vec<Posting>, DecimalError> {
    let count: usize = group.iter().map(missing).sum();
    let mut out = vec![];
    let mut hole = None;
    let mut weight = zero();
    for m in group {
        if missing(&m) > 0 {
            if count > 1 {
                errors.push(diagnostic(
                    m.posting.source.as_ref().unwrap_or(&d.source),
                    ErrorCode::Interpolation,
                    "Multiple missing numbers",
                ));
                return Ok(vec![]);
            }
            hole = Some((out.len(), m));
            continue;
        }
        if let Some(item) = resolve(m, d.date, None, tol)? {
            if count != 0 {
                weight = weight.add(&prices::weight(&item)?.number)?;
            }
            out.push(item);
        }
    }
    // A zero residual leaves no inventory position from which to inherit a scale.
    if hole.is_some() && weight.is_zero() {
        weight = zero();
    }
    if let Some((idx, m)) = hole
        && let Some(item) = resolve(m, d.date, Some(weight.neg()?), tol)?
    {
        out.insert(idx, item);
    }
    for p in &out {
        if let Some(c) = &p.cost
            && (p.units.number.is_zero() || c.number < zero())
        {
            errors.push(diagnostic(
                p.source.as_ref().unwrap_or(&d.source),
                ErrorCode::Interpolation,
                if p.units.number.is_zero() {
                    "Amount is zero with cost"
                } else {
                    "Cost is negative"
                },
            ));
        }
    }
    Ok(out)
}
