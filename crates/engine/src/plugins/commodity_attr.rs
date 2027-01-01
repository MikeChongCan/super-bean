use super::Output;
use superbean_types::*;

pub(super) fn run(entries: Vec<Directive>, _: &mut Options, config: Option<&str>) -> Output {
    let literal = parse_config(config.ok_or("commodity_attr needs a configuration")?)?;
    let Literal::Dict(attributes) = literal else {
        return Ok((entries, vec![config_error("commodity_attr")]));
    };
    let mut required = Vec::new();
    for (key, choices) in attributes {
        let values = match choices {
            Literal::Null => Vec::new(),
            Literal::List(values) | Literal::Tuple(values) | Literal::Set(values) => values,
            Literal::Bytes(data) => data
                .into_iter()
                .map(|byte| Literal::Number(byte.to_string().parse().unwrap()))
                .collect(),
            Literal::String(text) => text
                .chars()
                .map(|ch| Literal::String(ch.to_string()))
                .collect(),
            Literal::Dict(entries) => entries.into_iter().map(|(key, _)| key).collect(),
            _ => return Err("commodity attribute options must be iterable".into()),
        };
        let mut unique = Vec::new();
        for value in values {
            if !value.hashable() {
                return Err("unhashable commodity attribute option".into());
            }
            if !unique.contains(&value) {
                unique.push(value);
            }
        }
        required.push((key, unique));
    }
    let mut errors = Vec::new();
    for directive in &entries {
        let Entry::Commodity { currency } = &directive.entry else {
            continue;
        };
        for (key, allowed) in &required {
            let name = key.text();
            let value = match key {
                Literal::String(key) if key == "filename" => {
                    Some(Value::String(directive.source.filename.to_string()))
                }
                Literal::String(key) if key == "lineno" => Some(Value::Number(
                    directive.source.line.to_string().parse().unwrap(),
                )),
                Literal::String(key) => directive
                    .meta
                    .iter()
                    .find_map(|(k, v)| (key == k).then(|| v.clone())),
                _ => None,
            };
            let message = match value {
                None | Some(Value::Null) => {
                    format!("Missing attribute '{name}' for Commodity directive {currency}")
                }
                Some(value) => {
                    if allowed.is_empty() || allowed.iter().any(|choice| choice.matches(&value)) {
                        continue;
                    }
                    let options = allowed.iter().map(|choice| {
                        if let Literal::String(text) = choice {
                            Ok(text.as_str())
                        } else {
                            Err("commodity attribute options must be strings to report a mismatch")
                        }
                    }).collect::<Result<Vec<_>, _>>()?;
                    format!(
                        "Invalid value '{}' for attribute {name}, Commodity directive {currency}; valid options: {}",
                        metadata_text(&value),
                        options.join(", ")
                    )
                }
            };
            errors.push(Diagnostic {
                code: ErrorCode::PluginCheck,
                plugin_class: Some("CommodityError".into()),
                severity: Severity::Error,
                source: directive.source.clone(),
                message,
                entry: None,
            });
        }
    }
    Ok((entries, errors))
}

use super::shared::{Literal, config_error, parse_config};
fn metadata_text(value: &Value) -> String {
    match value {
        Value::String(text) | Value::Tag(text) | Value::Opaque { text, .. } => text.clone(),
        Value::Account(account) => account.to_string(),
        Value::Currency(currency) => currency.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Amount(amount) => format!("{} {}", amount.number, amount.currency),
        Value::Date(date) => date.to_string(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        _ => format!("{value:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plug_9_missing_required_attribute_is_an_error() {
        let config = Some("{'kind': ['cash']}");
        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-9-bad.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_entries, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert_eq!(errors[0].class(), "CommodityError");
        assert_eq!(errors[0].source.line, 2);

        let parsed = superbean_syntax::parse(
            "case.bean",
            include_bytes!("../../../../tests/ledgers/plugins/PLUG-9-good.bean"),
            Default::default(),
        );
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_clean, errors) = run(booked.directives, &mut Options::default(), config).unwrap();
        assert!(errors.is_empty());
    }
    #[test]
    fn plug_9_null_attribute_is_missing() {
        let ledger = b"2000-01-01 commodity USD\n  kind:\n";
        let parsed = superbean_syntax::parse("case.bean", ledger, Default::default());
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        let (_, errors) = run(
            booked.directives,
            &mut Options::default(),
            Some("{'kind': [None]}"),
        )
        .unwrap();
        assert_eq!(
            errors[0].message,
            "Missing attribute 'kind' for Commodity directive USD"
        );
    }
}
