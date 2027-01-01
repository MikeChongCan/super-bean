use super::Output;
use superbean_types::*;

use superbean_booking::prices;

fn format_inventory(inventory: &Inventory) -> String {
    const COMMON: [&str; 8] = ["USD", "EUR", "JPY", "CAD", "GBP", "AUD", "NZD", "CHF"];
    let mut positions: Vec<_> = inventory.iter().collect();
    let key = |position: &Position| {
        let currency = position.units.currency.as_str();
        (
            COMMON
                .iter()
                .position(|item| *item == currency)
                .unwrap_or(COMMON.len()),
            currency.chars().count(),
        )
    };
    positions.sort_by(|left, right| {
        key(left)
            .cmp(&key(right))
            .then_with(|| left.units.number.cmp(&right.units.number))
    });
    let values: Vec<_> = positions
        .iter()
        .map(|position| format!("{} {}", position.units.number, position.units.currency))
        .collect();
    format!("({})", values.join(", "))
}

fn sum_transaction(
    tx: &Transaction,
    income: &str,
) -> Result<Option<(Inventory, Inventory, Inventory)>, DecimalError> {
    let costed: Vec<_> = tx
        .postings
        .iter()
        .filter(|posting| posting.cost.is_some())
        .collect();
    if costed.is_empty() || costed.iter().any(|posting| posting.price.is_none()) {
        return Ok(None);
    }
    let mut prices_total = Inventory::default();
    let mut proceeds = Inventory::default();
    for posting in &tx.postings {
        if posting.cost.is_some() {
            let rate = posting
                .price
                .as_ref()
                .expect("all costed postings have a price");
            prices_total.add_amount(
                Amount {
                    number: posting.units.number.mul(&rate.number)?.neg()?,
                    currency: rate.currency.clone(),
                },
                None,
            )?;
        } else if posting.account.root() != income {
            proceeds.add_amount(prices::weight(posting)?, None)?;
        }
    }
    let mut difference = prices_total.clone();
    for position in proceeds.iter() {
        difference.add_amount(
            Amount {
                number: position.units.number.neg()?,
                currency: position.units.currency.clone(),
            },
            None,
        )?;
    }
    Ok(Some((prices_total, proceeds, difference)))
}

fn too_large(
    diff: &Inventory,
    meta: &Metadata,
    default: Option<&Decimal>,
) -> Result<bool, DecimalError> {
    let tolerances = meta.iter().find_map(|(key, value)| match (key, value) {
        ("__tolerances__", Value::Dict(dict)) => Some(dict),
        _ => None,
    });
    for position in diff.iter() {
        let amount = &position.units;
        let tolerance = tolerances.and_then(|dict| {
            let get = |currency: &str| {
                dict.iter().find_map(|(key, value)| match value {
                    Value::Number(value) if key == currency => Some(value),
                    _ => None,
                })
            };
            get(amount.currency.as_str())
                .or_else(|| get("*"))
                .or(default)
        });
        match tolerance {
            Some(tolerance) if amount.number.abs()? <= tolerance.add(tolerance)? => {}
            _ => return Ok(true),
        }
    }
    Ok(false)
}

pub(super) fn run(entries: Vec<Directive>, options: &mut Options, config: Option<&str>) -> Output {
    if config.is_some() {
        return Err("sellgains takes no configuration".into());
    }
    let mut errors = Vec::new();
    let default = options.inferred_tolerance_default.get(&Currency::from("*"));
    for directive in &entries {
        let Entry::Transaction(tx) = &directive.entry else {
            continue;
        };
        let Some((prices, proceeds, difference)) =
            sum_transaction(tx, &options.name_income).map_err(|error| error.to_string())?
        else {
            continue;
        };
        if too_large(&difference, &directive.meta, default).map_err(|error| error.to_string())? {
            errors.push(Diagnostic {
                code: ErrorCode::PluginCheck,
                plugin_class: Some("SellGainsError".into()),
                severity: Severity::Error,
                source: directive.source.clone(),
                message: format!(
                    "Invalid price vs. proceeds/gains: {} vs. {}; difference: {}",
                    format_inventory(&prices),
                    format_inventory(&proceeds),
                    format_inventory(&difference),
                ),
                entry: Some(RelatedEntry::Booked(Box::new(directive.clone()))),
            });
        }
    }
    Ok((entries, errors))
}

#[test]
fn plug_17_sellgains_matches_baseline_class_and_line() {
    let good = include_bytes!("../../../../tests/ledgers/plugins/PLUG-17-good.bean");
    let bad = include_bytes!("../../../../tests/ledgers/plugins/PLUG-17-bad.bean");
    super::shared::check_scenarios(run, good, bad, &[("SellGainsError", 7)]);
}

#[test]
fn plug_17_sellgains_orders_unknown_currencies_by_length_and_number() {
    let mut inventory = Inventory::default();
    for (currency, number) in [("XYZ", "3"), ("BAR", "1"), ("LONG", "-1")] {
        inventory
            .add_amount(
                Amount {
                    number: number.parse().unwrap(),
                    currency: currency.into(),
                },
                None,
            )
            .unwrap();
    }
    assert_eq!(format_inventory(&inventory), "(1 BAR, 3 XYZ, -1 LONG)");
}

#[test]
fn tol_8_sellgains_uses_missing_currency_default() {
    super::shared::check_scenarios(
        run,
        include_bytes!("../../../../tests/ledgers/plugins/TOL-8-good.bean"),
        include_bytes!("../../../../tests/ledgers/plugins/TOL-8-bad.bean"),
        &[("SellGainsError", 9)],
    );
}
