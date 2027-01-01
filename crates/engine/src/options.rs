use superbean_syntax::ParseResult;
use superbean_types::*;
use unicode_general_category::{GeneralCategory, get_general_category};
/// Add the account policy diagnostics that the baseline file API applies during parsing.
pub fn validate_accounts(result: &mut ParseResult) {
    let mut invalid = result
        .accounts
        .iter()
        .filter(|usage| {
            let account = usage.account.as_str();
            let Some((root, components)) = account.split_once(':') else {
                return true;
            };
            !usage.roots.iter().any(|allowed| allowed == root)
                || !components.chars().next().is_some_and(|first| {
                    matches!(
                        get_general_category(first),
                        GeneralCategory::UppercaseLetter | GeneralCategory::DecimalNumber
                    )
                })
        })
        .peekable();
    if invalid.peek().is_none() {
        return;
    }

    let diagnostics = std::mem::take(&mut result.diagnostics);
    let count = diagnostics.len();
    result
        .diagnostics
        .reserve(count + invalid.size_hint().1.unwrap_or_default());
    let mut diagnostics = diagnostics.into_iter();
    let mut emitted = 0;
    for usage in invalid {
        result
            .diagnostics
            .extend(diagnostics.by_ref().take(usage.diagnostic_index - emitted));
        emitted = usage.diagnostic_index;
        result.diagnostics.push(Diagnostic {
            code: ErrorCode::InvalidAccount,
            plugin_class: None,
            severity: Severity::Error,
            source: usage.source.clone(),
            message: format!("Invalid account name: {}", usage.account),
            entry: None,
        });
    }
    result.diagnostics.extend(diagnostics);
}
pub(crate) fn merge(main: &mut Options, child: Options) {
    main.operating_currency.extend(child.operating_currency);
    main.commodities.extend(child.commodities);
    fn combine(a: &mut Precision, b: Precision) {
        a.has_sign |= b.has_sign;
        a.integer_max = a.integer_max.max(b.integer_max);
        for (k, v) in b.fractional_dist {
            *a.fractional_dist.entry(k).or_default() += v;
        }
    }
    combine(&mut main.dcontext.default, child.dcontext.default);
    for (c, p) in child.dcontext.currencies {
        combine(main.dcontext.currencies.entry(c).or_default(), p);
    }
}
pub fn long_string_option(parsed: &ParseResult) -> Option<String> {
    parsed
        .declarations
        .iter()
        .rev()
        .find_map(|s| match &s.declaration {
            superbean_syntax::Declaration::Option(k, v) if k == "long_string_maxlines" => {
                Some(v.clone())
            }
            _ => None,
        })
}

/// The baseline packs file metadata as little-endian binary64. Keep the
/// integer significand and round discarded bits to nearest, ties to even.
pub(crate) fn stat_bytes(n: i128) -> [u8; 8] {
    if n == 0 {
        return [0; 8];
    }
    let sign = u64::from(n < 0) << 63;
    let n = n.unsigned_abs();
    let exp = n.ilog2();
    let mantissa = if exp <= 52 {
        n << (52 - exp)
    } else {
        let shift = exp - 52;
        let high = n >> shift;
        let low = n - (high << shift);
        let half = 1 << (shift - 1);
        high + u128::from(low > half || low == half && high & 1 == 1)
    };
    (sign | (((u64::from(exp) + 1022) << 52) + mantissa as u64)).to_le_bytes()
}
