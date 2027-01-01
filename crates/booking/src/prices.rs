//! Exchange rate lookup and conversion of booked postings.

use std::collections::{BTreeMap, BTreeSet};
use superbean_types::{Amount, Currency, Date, Decimal, DecimalError, Directive, Entry, Posting};

/// A currency and the currency in which it is quoted.
pub type Pair = (Currency, Currency);
/// One observed or derived exchange rate.
pub type Rate = (Date, Decimal);

/// Dated rates for each currency pair.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PriceMap {
    rates: BTreeMap<Pair, Vec<Rate>>,
    forward: Vec<Pair>,
}

impl PriceMap {
    /// Collect rates in directive order and construct reciprocal quotes.
    pub fn build(entries: &[Directive]) -> Result<Self, DecimalError> {
        let mut direct = BTreeMap::<Pair, Vec<Rate>>::new();
        let mut order = Vec::new();
        for entry in entries {
            if let Entry::Price { currency, amount } = &entry.entry
                && *currency != amount.currency
            {
                let pair = (currency.clone(), amount.currency.clone());
                let rates = direct.entry(pair.clone()).or_insert_with(|| {
                    order.push(pair);
                    Vec::new()
                });
                rates.push((entry.date, amount.number.clone()));
            }
        }

        let mut result = Self::default();
        let mut forward_pairs = BTreeSet::new();
        for pair in &order {
            let Some(mut rates) = direct.remove(pair) else {
                continue;
            };
            let mut forward = pair.clone();
            let mut inverse = reversed(&forward);
            if let Some(mut opposite) = direct.remove(&inverse) {
                if opposite.len() > rates.len() {
                    std::mem::swap(&mut forward, &mut inverse);
                    std::mem::swap(&mut rates, &mut opposite);
                }
                for (date, number) in opposite {
                    if !number.is_zero() {
                        rates.push((date, reciprocal(&number)?));
                    }
                }
            }
            let by_date: BTreeMap<_, _> = rates.into_iter().collect();
            let inverse_rates = by_date
                .iter()
                .filter(|(_, rate)| !rate.is_zero())
                .map(|(&date, rate)| Ok((date, reciprocal(rate)?)))
                .collect::<Result<_, DecimalError>>()?;
            forward_pairs.insert(forward.clone());
            result.rates.insert(forward, by_date.into_iter().collect());
            result.rates.insert(inverse, inverse_rates);
        }
        result.forward = order
            .into_iter()
            .filter(|pair| forward_pairs.contains(pair))
            .collect();
        Ok(result)
    }

    /// Pairs chosen as the source of reciprocal quotes.
    pub fn forward_pairs(&self) -> &[Pair] {
        &self.forward
    }

    /// All rates in date order for this directed pair.
    pub fn all(&self, base: &Currency, quote: &Currency) -> &[Rate] {
        self.rates
            .get(&(base.clone(), quote.clone()))
            .map_or(&[], Vec::as_slice)
    }

    /// The rate on or before the date, or the latest rate when the date is absent.
    /// A same-currency rate always exists and has no date.
    pub fn get(
        &self,
        base: &Currency,
        quote: &Currency,
        date: Option<Date>,
    ) -> Option<(Option<Date>, Decimal)> {
        if base == quote {
            return Some((None, "1".parse::<Decimal>().expect("decimal one")));
        }
        let rates = self.all(base, quote);
        let end = date.map_or(rates.len(), |date| rates.partition_point(|r| r.0 <= date));
        let (date, rate) = rates[..end].last()?;
        Some((Some(*date), rate.clone()))
    }

    /// Project historical rates quoted in one currency into another.
    pub fn project(
        &self,
        from: &Currency,
        to: &Currency,
        bases: Option<&BTreeSet<Currency>>,
    ) -> Result<Self, DecimalError> {
        let mut result = self.clone();
        if from == to {
            return Ok(result);
        }
        for ((base, quote), rates) in &self.rates {
            if quote != from || bases.is_some_and(|bases| !bases.contains(base)) {
                continue;
            }
            let pair = (base.clone(), to.clone());
            let inverse = reversed(&pair);
            let existing = self.all(base, to);
            let mut direct = Vec::new();
            let mut opposite = Vec::new();
            for (date, rate) in rates {
                let Some((Some(exchange_date), exchange)) = self.get(from, to, Some(*date)) else {
                    continue;
                };
                if existing
                    .binary_search_by_key(&exchange_date, |r| r.0)
                    .is_ok()
                {
                    continue;
                }
                let value = rate.mul(&exchange)?;
                let inverse_value = if value.is_zero() {
                    "0".parse().expect("decimal zero")
                } else {
                    reciprocal(&value)?
                };
                direct.push((*date, value));
                opposite.push((*date, inverse_value));
            }
            for (key, added) in [(pair, direct), (inverse, opposite)] {
                if !added.is_empty() {
                    let rates = result.rates.entry(key).or_default();
                    rates.extend(added);
                    rates.sort();
                }
            }
        }
        Ok(result)
    }

    /// Convert an amount directly, then try each specified intermediate currency.
    pub fn convert_amount(
        &self,
        amount: &Amount,
        target: &Currency,
        date: Option<Date>,
        via: &[Currency],
    ) -> Result<Amount, DecimalError> {
        if let Some((_, rate)) = self.get(&amount.currency, target, date) {
            return scale(amount, &rate, target);
        }
        for mid in via {
            if let Some((_, first)) = self.get(&amount.currency, mid, date)
                && let Some((_, second)) = self.get(mid, target, date)
            {
                return scale(&scale(amount, &first, mid)?, &second, target);
            }
        }
        Ok(amount.clone())
    }

    /// Use the posting's cost currency, or its price currency, as a possible intermediate.
    pub fn convert_position(
        &self,
        posting: &Posting,
        target: &Currency,
        date: Option<Date>,
    ) -> Result<Amount, DecimalError> {
        let via = quote_currency(posting).map_or(&[][..], std::slice::from_ref);
        self.convert_amount(&posting.units, target, date, via)
    }

    /// Market value in the posting's cost or price currency, if a rate is available.
    pub fn value(&self, posting: &Posting, date: Option<Date>) -> Result<Amount, DecimalError> {
        if let Some(quote) = quote_currency(posting) {
            return self.convert_amount(&posting.units, quote, date, &[]);
        }
        Ok(posting.units.clone())
    }
}

fn reversed(pair: &Pair) -> Pair {
    (pair.1.clone(), pair.0.clone())
}

fn reciprocal(number: &Decimal) -> Result<Decimal, DecimalError> {
    "1".parse::<Decimal>().expect("decimal one").div(number)
}

fn quote_currency(posting: &Posting) -> Option<&Currency> {
    posting
        .cost
        .as_ref()
        .map(|cost| &cost.currency)
        .or_else(|| posting.price.as_ref().map(|price| &price.currency))
}

/// The last price directive strictly before the date for each directed pair.
pub fn last_price_entries(entries: &[Directive], date: Date) -> Vec<&Directive> {
    let mut last = BTreeMap::new();
    for (index, entry) in entries
        .iter()
        .take_while(|entry| entry.date < date)
        .enumerate()
    {
        if let Entry::Price { currency, amount } = &entry.entry {
            last.insert((currency, &amount.currency), (index, entry));
        }
    }
    let mut result: Vec<_> = last.into_values().collect();
    result.sort_by_key(|(index, _)| *index);
    result.into_iter().map(|(_, entry)| entry).collect()
}

fn scale(units: &Amount, rate: &Decimal, currency: &Currency) -> Result<Amount, DecimalError> {
    Ok(Amount {
        number: units.number.mul(rate)?,
        currency: currency.clone(),
    })
}

/// Original posting units.
pub fn units(posting: &Posting) -> &Amount {
    &posting.units
}

/// Total lot cost, or the posting's units when there is no cost.
pub fn cost(posting: &Posting) -> Result<Amount, DecimalError> {
    if let Some(cost) = &posting.cost {
        return scale(&posting.units, &cost.number, &cost.currency);
    }
    Ok(posting.units.clone())
}

/// The amount this posting adds to the transaction balance.
pub fn weight(posting: &Posting) -> Result<Amount, DecimalError> {
    if posting.cost.is_none()
        && let Some(price) = &posting.price
    {
        return scale(&posting.units, &price.number, &price.currency);
    }
    cost(posting)
}
