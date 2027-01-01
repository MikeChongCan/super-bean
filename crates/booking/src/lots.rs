use super::*;
use std::cmp::Reverse;

#[derive(Default)]
pub(super) struct Ledger(HashMap<Account, AccountLots>);
#[derive(Default)]
struct AccountLots {
    assets: HashMap<Currency, Lots>,
    quotes: HashMap<Currency, usize>,
}
#[derive(Default)]
struct Lots {
    ids: HashMap<Option<Cost>, usize>,
    rows: BTreeMap<usize, Lot>,
    dates: BTreeMap<Option<Date>, BTreeSet<usize>>,
    prices: BTreeSet<(Reverse<Decimal>, usize)>,
    signs: [usize; 2],
    next: usize,
}
struct Lot {
    balance: Decimal,
    cost: Option<Cost>,
}
fn only<K: Clone, V>(map: &HashMap<K, V>) -> Option<K> {
    (map.len() == 1).then(|| map.keys().next().unwrap().clone())
}
pub(super) struct Matched {
    pub posting: ParsedPosting,
    pub lot: Option<Cost>,
}
type Failure = Box<Diagnostic>;
impl Ledger {
    pub fn units(&self, a: &Account) -> Option<Currency> {
        only(&self.0.get(a)?.assets)
    }
    pub fn infer(&self, p: &ParsedPosting) -> Option<Currency> {
        let a = self.0.get(&p.account)?;
        if p.cost.is_some() || p.price.is_some() {
            only(&a.quotes)
        } else {
            only(&a.assets)
        }
    }
    pub fn add(&mut self, p: &Posting) -> Result<(), DecimalError> {
        if p.units.number.is_zero() {
            return Ok(());
        }
        let a = self.0.entry(p.account.clone()).or_default();
        let lots = a.assets.entry(p.units.currency.clone()).or_default();
        let key = &p.cost;
        let change = &p.units.number;
        if let Some(&id) = lots.ids.get(key) {
            let lot = lots.rows.get_mut(&id).unwrap();
            let new = lot.balance.add(change)?;
            lots.signs[lot.balance.is_signed() as usize] -= 1;
            if !new.is_zero() {
                lots.signs[new.is_signed() as usize] += 1;
                lot.balance = new;
                return Ok(());
            }
            lots.ids.remove(key);
            lots.rows.remove(&id);
            if let Some(c) = &p.cost {
                let date = c.date;
                let same_day = lots.dates.get_mut(&date).unwrap();
                same_day.remove(&id);
                if same_day.is_empty() {
                    lots.dates.remove(&date);
                }
                lots.prices.remove(&(Reverse(c.number.clone()), id));
                let n = a.quotes.get_mut(&c.currency).unwrap();
                *n -= 1;
                if *n == 0 {
                    a.quotes.remove(&c.currency);
                }
            }
            if lots.rows.is_empty() {
                a.assets.remove(&p.units.currency);
            }
        } else {
            let id = lots.next;
            lots.next += 1;
            lots.ids.insert(key.clone(), id);
            lots.rows.insert(
                id,
                Lot {
                    balance: change.clone(),
                    cost: p.cost.clone(),
                },
            );
            lots.signs[change.is_signed() as usize] += 1;
            if let Some(c) = &p.cost {
                lots.dates.entry(c.date).or_default().insert(id);
                lots.prices.insert((Reverse(c.number.clone()), id));
                *a.quotes.entry(c.currency.clone()).or_default() += 1;
            }
        }
        Ok(())
    }
    pub fn reduce(
        &self,
        group: Vec<ParsedPosting>,
        methods: &HashMap<Account, Booking>,
        default: Booking,
        source: &Source,
    ) -> Result<Vec<Matched>, Failure> {
        let mut output = vec![];
        // Only matched lots change here. New lots are invisible until the transaction ends.
        let mut reserved: HashMap<(&Account, &Currency, usize), Decimal> = HashMap::new();
        let mut exhausted = HashMap::new();
        for p in &group {
            let method = methods.get(&p.account).copied().unwrap_or(default);
            let plain = || Matched {
                posting: p.clone(),
                lot: None,
            };
            let (
                Some(spec),
                Known(ParsedAmount {
                    number: Known(n),
                    currency: Known(unit),
                }),
            ) = (&p.cost, &p.units)
            else {
                output.push(plain());
                continue;
            };
            let Some(lots) = self.0.get(&p.account).and_then(|a| a.assets.get(unit)) else {
                output.push(plain());
                continue;
            };
            let opposite = !n.is_signed();
            let opposite_key = (&p.account, unit, opposite);
            if method == Booking::None
                || n.is_zero()
                || lots.signs[opposite as usize]
                    == exhausted.get(&opposite_key).copied().unwrap_or(0)
            {
                output.push(plain());
                continue;
            }
            let failed = |msg: &str| Box::new(diagnostic(source, ErrorCode::Booking, msg));
            let math = |e: DecimalError| failed(&e.to_string());
            let number = interpolate::per_unit(spec, n).map_err(math)?;
            let key = |id| (&p.account, unit, id);
            let mut remaining = n.abs().map_err(math)?;
            let mut any_match = false;
            let mut chosen = vec![];
            let strict = matches!(method, Booking::Strict | Booking::StrictWithSize);
            let ids: Box<dyn Iterator<Item = usize>> = match method {
                Booking::Strict | Booking::StrictWithSize if spec.date.is_some() => {
                    Box::new(lots.dates.get(&spec.date).into_iter().flatten().copied())
                }
                Booking::Strict | Booking::StrictWithSize if number.is_some() => {
                    let price = Reverse(number.clone().unwrap());
                    Box::new(
                        lots.prices
                            .range((price.clone(), 0)..=(price, usize::MAX))
                            .map(|x| x.1),
                    )
                }
                Booking::Fifo => Box::new(lots.dates.values().flatten().copied()),
                Booking::Lifo => Box::new(lots.dates.values().rev().flatten().copied()),
                Booking::Hifo => Box::new(lots.prices.iter().map(|x| x.1)),
                _ => Box::new(lots.rows.keys().copied()),
            };
            for id in ids {
                let lot = &lots.rows[&id];
                let size = if let Some(v) = reserved.get(&key(id)) {
                    v.clone()
                } else {
                    lot.balance.abs().map_err(math)?
                };
                if size.is_zero() {
                    continue;
                }
                let Some(c) = &lot.cost else { continue };
                if known(&spec.currency) != Some(&c.currency)
                    || number.as_ref().is_some_and(|v| v != &c.number)
                    || spec.label.is_some() && spec.label != c.label
                    || spec.date.is_some() && spec.date != c.date
                {
                    continue;
                }
                if method == Booking::Average {
                    return Err(failed("AVERAGE is unsupported"));
                }
                any_match = true;
                if !strict && lot.balance.is_signed() != opposite {
                    continue;
                }
                chosen.push((id, size.clone()));
                if !strict {
                    if size >= remaining {
                        break;
                    }
                    remaining = remaining.sub(&size).map_err(math)?;
                }
            }
            if !any_match {
                return Err(Box::new(diagnostic(
                    source,
                    ErrorCode::Reduction,
                    "No position matches the reduction",
                )));
            }
            if strict && chosen.len() > 1 {
                let total = chosen
                    .iter()
                    .try_fold(zero(), |total, (id, size)| {
                        if lots.rows[id].balance.is_signed() {
                            total.sub(size)
                        } else {
                            total.add(size)
                        }
                    })
                    .map_err(math)?;
                if total.add(n).map_err(math)?.is_zero() {
                    for (id, size) in chosen {
                        let negative = lots.rows[&id].balance.is_signed();
                        reserved.insert(key(id), zero());
                        *exhausted.entry((&p.account, unit, negative)).or_default() += 1;
                        let quantity = if negative {
                            size
                        } else {
                            size.neg().map_err(math)?
                        };
                        output.push(matched(p, unit, quantity, &lots.rows[&id]));
                    }
                    continue;
                }
                if method == Booking::StrictWithSize
                    && let Some(exact) = chosen
                        .iter()
                        .filter(|(id, size)| {
                            *size == remaining && lots.rows[id].balance.is_signed() == opposite
                        })
                        .min_by_key(|(id, _)| lots.rows[id].cost.as_ref().and_then(|c| c.date))
                {
                    chosen = vec![exact.clone()];
                } else {
                    return Err(failed("Ambiguous lots"));
                }
            }
            remaining = n.abs().map_err(math)?;
            for (id, size) in chosen {
                let lot = &lots.rows[&id];
                let taken = size.clone().min(remaining.clone());
                let new_size = if lot.balance.is_signed() == opposite {
                    size.sub(&taken)
                } else {
                    size.add(&taken)
                }
                .map_err(math)?;
                if new_size.is_zero() {
                    *exhausted.entry(opposite_key).or_default() += 1;
                }
                reserved.insert(key(id), new_size);
                remaining = remaining.sub(&taken).map_err(math)?;
                let quantity = if n.is_signed() {
                    taken.neg().map_err(math)?
                } else {
                    taken
                };
                output.push(matched(p, unit, quantity, lot));
                if remaining.is_zero() {
                    break;
                }
            }
            if !remaining.is_zero() {
                return Err(failed("Insufficient lots"));
            }
        }
        Ok(output)
    }
}

fn matched(posting: &ParsedPosting, unit: &Currency, number: Decimal, lot: &Lot) -> Matched {
    let mut posting = posting.clone();
    posting.units = Known(ParsedAmount {
        currency: Known(unit.clone()),
        number: Known(number),
    });
    Matched {
        posting,
        lot: lot.cost.clone(),
    }
}
