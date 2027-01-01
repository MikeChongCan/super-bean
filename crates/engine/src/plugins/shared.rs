use super::*;

// The loader catches exceptions per function, even inside a plugin set.
pub(super) fn series(
    mut entries: Vec<Directive>,
    options: &mut Options,
    config: Option<&str>,
    checks: &[Native],
) -> Output {
    let mut errors = vec![];
    for check in checks {
        match check(entries.clone(), options, config) {
            Ok((next, issues)) => {
                entries = next;
                errors.extend(issues);
            }
            Err(message) => errors.push(Diagnostic {
                code: ErrorCode::Plugin,
                plugin_class: Some("LoadError".into()),
                source: Source::plugin("<load>", 0),
                entry: None,
                message,
                severity: Severity::Error,
            }),
        }
    }
    Ok((entries, errors))
}

use std::{iter::Peekable, str::Chars};

#[cfg(test)]
pub(super) fn check_scenarios(
    run: super::Native,
    good: &[u8],
    bad: &[u8],
    expected: &[(&str, i64)],
) {
    for (contents, expected) in [(good, &[][..]), (bad, expected)] {
        let mut parsed = superbean_syntax::parse("probe.bean", contents, Default::default());
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        parsed.directives.sort_by_key(ParsedDirective::sort_key);
        let booked = superbean_booking::book(&parsed.directives, &parsed.options);
        assert!(booked.diagnostics.is_empty(), "{:?}", booked.diagnostics);
        let (entries, diagnostics) =
            run(booked.directives.clone(), &mut parsed.options, None).unwrap();
        assert_eq!(entries, booked.directives);
        assert!(
            diagnostics
                .iter()
                .all(|error| error.source.filename.as_ref() == "probe.bean")
        );
        let actual: Vec<_> = diagnostics
            .iter()
            .map(|error| (error.class(), error.source.line))
            .collect();
        assert_eq!(actual, expected);
    }
}

pub(super) fn zero_balance(
    source: Source,
    meta: Metadata,
    date: Date,
    account: &Account,
    currency: &Currency,
) -> Result<Directive, String> {
    let (year, month, day) = date.ymd();
    let next = Date::new(year, month, day + 1)
        .or_else(|_| Date::new(year, month + 1, 1))
        .or_else(|_| Date::new(year + 1, 1, 1))
        .map_err(|_| "date value out of range")?;
    Ok(Directive {
        source,
        span: None,
        meta,
        date: next,
        entry: Entry::Balance {
            account: account.clone(),
            amount: Amount {
                number: "0".parse().unwrap(),
                currency: currency.clone(),
            },
            tolerance: None,
            diff_amount: None,
        },
    })
}

pub(super) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(s) | Value::Tag(s) => !s.is_empty(),
        Value::Number(number) => !number.is_zero(),
        Value::List(items) | Value::Tuple(items) => !items.is_empty(),
        Value::Dict(fields) => fields.iter().len() != 0,
        _ => true,
    }
}

pub(super) struct AccountRegex(superbean_regex::Regex);

impl AccountRegex {
    pub(super) fn new(pattern: &str) -> Result<Self, String> {
        superbean_regex::Regex::new(pattern, false)
            .map(Self)
            .map_err(|e| e.to_string())
    }
    pub(super) fn is_match(&self, text: &str) -> Result<bool, String> {
        self.0.prefix(text).map_err(|e| e.to_string())
    }
    pub(super) fn is_search(&self, text: &str) -> Result<bool, String> {
        self.0.is_match(text).map_err(|e| e.to_string())
    }
}

pub(super) fn config_error(plugin: &str) -> Diagnostic {
    Diagnostic {
        code: ErrorCode::PluginCheck,
        plugin_class: Some("ConfigError".into()),
        severity: Severity::Error,
        source: Source::plugin("<commodity_attr>", 0),
        message: format!("Invalid configuration for {plugin} plugin; skipping."),
        entry: None,
    }
}

#[derive(PartialEq)]
pub(super) enum Literal {
    Bytes(Vec<u8>),
    Ellipsis,
    Complex(Decimal, Decimal),
    String(String),
    Number(Decimal),
    Float(Decimal),
    Bool(bool),
    Null,
    List(Vec<Literal>),
    Tuple(Vec<Literal>),
    Dict(Vec<(Literal, Literal)>),
    Set(Vec<Literal>),
}

impl Literal {
    pub(super) fn hashable(&self) -> bool {
        match self {
            Self::List(_) | Self::Dict(_) | Self::Set(_) => false,
            Self::Tuple(values) => values.iter().all(Self::hashable),
            _ => true,
        }
    }

    pub(super) fn text(&self) -> String {
        match self {
            Self::String(text) => text.clone(),
            Self::Ellipsis => "Ellipsis".into(),
            Self::Complex(real, imag) if real.is_zero() => format!("{imag}j"),
            Self::Complex(real, imag) => {
                format!("({real}{}{imag}j)", if imag.is_signed() { "" } else { "+" })
            }
            Self::Bytes(data) => format!("b'{data:?}'"),
            Self::Number(value) | Self::Float(value) => value.to_string(),
            Self::Bool(true) => "True".into(),
            Self::Bool(false) => "False".into(),
            Self::Null => "None".into(),
            _ => "<value>".into(),
        }
    }

    pub(super) fn matches(&self, value: &Value) -> bool {
        fn boolean_number(value: bool) -> Decimal {
            if value { "1" } else { "0" }.parse().unwrap()
        }

        match (self, value) {
            (Self::String(expected), Value::String(actual) | Value::Tag(actual)) => {
                expected == actual
            }
            (Self::String(expected), Value::Account(actual)) => expected == actual.as_str(),
            (Self::String(expected), Value::Currency(actual)) => expected == actual.as_str(),
            (Self::Number(expected) | Self::Float(expected), Value::Number(actual)) => {
                expected == actual
            }
            (Self::Bool(expected), Value::Bool(actual)) => expected == actual,
            (Self::Number(expected) | Self::Float(expected), Value::Bool(actual)) => {
                *expected == boolean_number(*actual)
            }
            (Self::Bool(expected), Value::Number(actual)) => boolean_number(*expected) == *actual,
            (Self::Tuple(expected), Value::Tuple(actual)) => {
                expected.len() == actual.len()
                    && expected
                        .iter()
                        .zip(actual)
                        .all(|(expected, actual)| expected.matches(actual))
            }
            (Self::Complex(real, imag), _) => {
                imag.is_zero() && Self::Number(real.clone()).matches(value)
            }
            (Self::Null, Value::Null) => true,
            _ => false,
        }
    }
}

pub(super) fn parse_config(config: &str) -> Result<Literal, String> {
    let mut parser = LiteralParser(config.chars().peekable());
    parser
        .top_level()
        .ok_or_else(|| "NeedsPython: plugin configuration requires Python evaluation".into())
}

struct LiteralParser<'a>(Peekable<Chars<'a>>);

impl LiteralParser<'_> {
    fn top_level(&mut self) -> Option<Literal> {
        let first = self.value(0)?;
        if self.peek().is_none() {
            return Some(first);
        }
        let mut items = vec![first];
        while self.consume(',') {
            if self.peek().is_none() {
                break;
            }
            items.push(self.value(0)?);
        }
        self.peek().is_none().then_some(Literal::Tuple(items))
    }

    fn peek(&mut self) -> Option<char> {
        loop {
            match self.0.peek().copied()? {
                '#' => while self.0.next_if(|&ch| ch != '\n').is_some() {},
                ch if ch.is_whitespace() => {
                    self.0.next();
                }
                ch => return Some(ch),
            }
        }
    }

    fn consume(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.0.next();
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: usize) -> Option<Literal> {
        let value = self.atom(depth)?;
        if let Literal::Number(ref real) | Literal::Float(ref real) = value
            && matches!(self.peek(), Some('+' | '-'))
        {
            let negative = self.0.next()? == '-';
            if !matches!(self.peek()?, '0'..='9' | '.') {
                return None;
            }
            let Literal::Complex(_, imag) = self.atom(depth)? else {
                return None;
            };
            return Some(Literal::Complex(
                binary64_decimal(real).ok()?,
                if negative { imag.neg().ok()? } else { imag },
            ));
        }
        Some(value)
    }

    fn atom(&mut self, depth: usize) -> Option<Literal> {
        if depth > 64 {
            return None;
        }
        let ch = self.peek()?;
        let next = depth + 1;
        Some(match ch {
            '\'' | '"' | 'r' | 'R' | 'u' | 'U' | 'b' | 'B' => self.strings()?,
            '{' => {
                self.0.next();
                if self.consume('}') {
                    Literal::Dict(vec![])
                } else {
                    let first = self.value(next)?;
                    if self.consume(':') {
                        Literal::Dict(self.dict(first, next)?)
                    } else {
                        let items = self.sequence('}', Some(first), next)?;
                        if !items.iter().all(Literal::hashable) {
                            return None;
                        }
                        Literal::Set(items)
                    }
                }
            }
            '[' | '(' => {
                self.0.next();
                let end = if ch == '[' { ']' } else { ')' };
                if ch == '(' && !self.consume(')') {
                    let first = self.value(next)?;
                    if self.consume(')') {
                        first
                    } else {
                        Literal::Tuple(self.sequence(end, Some(first), next)?)
                    }
                } else if ch == '(' {
                    Literal::Tuple(vec![])
                } else {
                    Literal::List(self.sequence(end, None, next)?)
                }
            }
            _ => {
                let mut token = String::new();
                if matches!(ch, '-' | '+') {
                    token.push(self.0.next()?);
                    self.peek();
                }
                while let Some(&c) = self.0.peek() {
                    if !(c.is_ascii_alphanumeric()
                        || matches!(c, '_' | '.')
                        || (matches!(c, '+' | '-')
                            && token.ends_with(['e', 'E'])
                            && !token.contains(['x', 'X'])))
                    {
                        break;
                    }
                    token.push(self.0.next()?);
                }
                match token.as_str() {
                    "..." => Literal::Ellipsis,
                    "None" => Literal::Null,
                    "True" => Literal::Bool(true),
                    "False" => Literal::Bool(false),
                    "set" if self.consume('(') && self.consume(')') => Literal::Set(vec![]),
                    _ => {
                        if let Some(imag) = token.strip_suffix(['j', 'J']) {
                            return Some(Literal::Complex(
                                "0".parse().ok()?,
                                binary64_decimal(&number_literal(imag)?).ok()?,
                            ));
                        }
                        let number = number_literal(&token)?;
                        let unsigned = token.trim_start_matches(['-', '+']);
                        if !["0x", "0X", "0b", "0B", "0o", "0O"]
                            .iter()
                            .any(|prefix| unsigned.starts_with(prefix))
                            && token.contains(['.', 'e', 'E'])
                        {
                            Literal::Float(binary64_decimal(&number).ok()?)
                        } else {
                            Literal::Number(number)
                        }
                    }
                }
            }
        })
    }

    fn strings(&mut self) -> Option<Literal> {
        let mut bytes = None;
        let mut text = String::new();
        while matches!(
            self.peek(),
            Some('\'' | '"' | 'r' | 'R' | 'u' | 'U' | 'b' | 'B')
        ) {
            let mut prefix = String::new();
            while let Some(c) = self.0.next_if(char::is_ascii_alphabetic) {
                prefix.push(c.to_ascii_lowercase());
            }
            if !matches!(prefix.as_str(), "" | "r" | "u" | "b" | "br" | "rb") {
                return None;
            }
            let binary = prefix.contains('b');
            if *bytes.get_or_insert(binary) != binary {
                return None;
            }
            text.push_str(&self.string(prefix.contains('r'), binary)?);
        }
        Some(if bytes? {
            Literal::Bytes(text.chars().map(|c| c as u8).collect())
        } else {
            Literal::String(text)
        })
    }

    fn string(&mut self, raw: bool, binary: bool) -> Option<String> {
        let quote = self.0.next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let triple = self.0.clone().take(2).eq([quote, quote]);
        if triple {
            self.0.nth(1);
        }
        let mut result = String::new();
        while let Some(ch) = self.0.next() {
            if binary && !ch.is_ascii() {
                return None;
            }
            if ch == quote {
                if triple {
                    if !self.0.clone().take(2).eq([quote, quote]) {
                        result.push(ch);
                        continue;
                    }
                    self.0.nth(1);
                }
                return Some(result);
            }
            if !triple && (ch == '\n' || ch == '\r') {
                return None;
            }
            if ch != '\\' {
                result.push(ch);
                continue;
            }
            let escaped = self.0.next()?;
            if raw {
                result.push('\\');
                result.push(escaped);
                continue;
            }
            match escaped {
                '\n' => {}
                '\\' | '\'' | '"' => result.push(escaped),
                'a' => result.push('\u{7}'),
                'b' => result.push('\u{8}'),
                't' => result.push('\t'),
                'n' => result.push('\n'),
                'v' => result.push('\u{b}'),
                'f' => result.push('\u{c}'),
                'r' => result.push('\r'),
                'N' if !binary => return None,
                'x' | 'u' | 'U' if !binary || escaped == 'x' => {
                    let digits = match escaped {
                        'x' => 2,
                        'u' => 4,
                        _ => 8,
                    };
                    let mut code = 0;
                    for _ in 0..digits {
                        code = code * 16 + self.0.next()?.to_digit(16)?;
                    }
                    result.push(char::from_u32(code)?);
                }
                '0'..='7' => {
                    let mut code = escaped.to_digit(8)?;
                    for _ in 0..2 {
                        let Some(ch) = self.0.next_if(|&ch| matches!(ch, '0'..='7')) else {
                            break;
                        };
                        code = code * 8 + ch.to_digit(8)?;
                    }
                    result.push(char::from_u32(code)?);
                }
                _ => {
                    result.push('\\');
                    result.push(escaped);
                }
            }
        }
        None
    }

    fn sequence(
        &mut self,
        end: char,
        first: Option<Literal>,
        depth: usize,
    ) -> Option<Vec<Literal>> {
        let mut items = match first {
            Some(first) => vec![first],
            None if self.consume(end) => return Some(vec![]),
            None => vec![self.value(depth)?],
        };
        while self.consume(',') {
            if self.consume(end) {
                return Some(items);
            }
            items.push(self.value(depth)?);
        }
        self.consume(end).then_some(items)
    }

    fn dict(&mut self, mut key: Literal, depth: usize) -> Option<Vec<(Literal, Literal)>> {
        let mut pairs = Vec::new();
        loop {
            if !key.hashable() {
                return None;
            }
            let value = self.value(depth)?;
            if let Some((_, old)) = pairs.iter_mut().find(|(old, _)| *old == key) {
                *old = value;
            } else {
                pairs.push((key, value));
            }
            if self.consume('}') {
                return Some(pairs);
            }
            if !self.consume(',') {
                return None;
            }
            if self.consume('}') {
                return Some(pairs);
            }
            key = self.value(depth)?;
            if !self.consume(':') {
                return None;
            }
        }
    }
}

fn number_literal(token: &str) -> Option<Decimal> {
    let digits = token.strip_prefix(['-', '+']).unwrap_or(token);
    if digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let token = token.replace('_', "");
    let unsigned = token.strip_prefix(['-', '+']).unwrap_or(&token);
    for (prefixes, radix) in [(["0x", "0X"], 16), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = prefixes
            .iter()
            .find_map(|prefix| unsigned.strip_prefix(prefix))
        {
            let number = u128::from_str_radix(digits, radix).ok()?;
            return format!("{}{number}", if token.starts_with('-') { "-" } else { "" })
                .parse()
                .ok();
        }
    }
    token.parse().ok()
}

// Keep the baseline's binary configuration rounding out of ledger arithmetic.
pub(super) fn binary64_decimal(value: &Decimal) -> Result<Decimal, DecimalError> {
    if value.is_zero() {
        return Ok(value.clone());
    }
    let mut scaled = value.abs()?;
    let one: Decimal = "1".parse().unwrap();
    let two: Decimal = "2".parse().unwrap();
    let mut exponent = 0;
    while scaled >= two {
        if exponent == 1023 {
            return Err(DecimalError::Overflow);
        }
        scaled = scaled.div(&two)?;
        exponent += 1;
    }
    while scaled < one && exponent > -1022 {
        scaled = scaled.mul(&two)?;
        exponent -= 1;
    }
    let significand_scale: Decimal = "4503599627370496".parse().unwrap();
    let mut rounded = scaled
        .mul(&significand_scale)?
        .quantize(&one)?
        .div(&significand_scale)?;
    if exponent == 1023 && rounded >= two {
        return Err(DecimalError::Overflow);
    }
    for _ in 0..exponent {
        rounded = rounded.mul(&two)?;
    }
    for _ in exponent..0 {
        rounded = rounded.div(&two)?;
    }
    if value.is_signed() {
        rounded.neg()
    } else {
        Ok(rounded)
    }
}
