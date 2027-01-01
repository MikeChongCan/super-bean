use crate::ParseResult;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::{self, Write},
    ops::Range,
    sync::LazyLock,
};
use superbean_types::{
    Amount, Booking, CostSpec, Currency, Decimal, DecimalError, DisplayContext, Entry, Field,
    Metadata, ParsedAmount, ParsedDirective, ParsedPosting, PriceSpec, Value,
};

/// Column controls for the text formatter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatOptions {
    /// Width of the text before the amount.
    pub prefix_width: Option<usize>,
    /// Minimum width of the written number.
    pub num_width: Option<usize>,
    /// One-based currency column. Takes precedence over the two widths.
    pub currency_column: Option<usize>,
}

static ACCOUNT_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s+)\p{Lu}[\p{L}\d-]*(?::[\p{Lu}\d][\p{L}\d-]*)+").unwrap());
const AMOUNT: &str =
    r"(\s+)([+-]?\s*\d[\d,]*(?:\.\d*)?)\s+((?:[A-Z][A-Z0-9_]*|/[A-Z](?:[A-Z0-9_]*[A-Z0-9])?)\b.*)";
static POSTING_AMOUNT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^{AMOUNT}$")).unwrap());
static DATED_AMOUNT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^(\\d+.\\d+.\\d+[^\";]*?){AMOUNT}$")).unwrap());

struct Alignment<'a> {
    prefix: &'a str,
    number: &'a str,
    rest: &'a str,
}
impl Alignment<'_> {
    fn prefix_width(&self) -> usize {
        self.prefix.chars().count()
    }

    fn num_width(&self) -> usize {
        self.number.chars().count()
    }
}

fn amount_line(line: &str, account_end: Option<usize>) -> Option<Alignment<'_>> {
    let (prefix, number, rest) = if let Some(end) = account_end {
        let (_, [_, number, rest]) = POSTING_AMOUNT.captures(&line[end..])?.extract();
        (&line[..end], number, rest)
    } else {
        let (_, [prefix, _, number, rest]) = DATED_AMOUNT.captures(line)?.extract();
        (prefix, number, rest)
    };
    Some(Alignment {
        prefix,
        number: number.trim_start(),
        rest,
    })
}

/// Align written amounts with the same text rules as `bean-format`.
///
/// Accepts UTF-8 text and emits LF line endings.
pub fn format_ledger(text: &str, options: FormatOptions) -> String {
    let mut indents = BTreeMap::<usize, usize>::new();
    let mut prefix_width = 0;
    let mut num_width = 0;
    let mut lines = Vec::new();
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for line in normalized.split_terminator('\n') {
        let account = ACCOUNT_LINE.captures(line);
        let indent = account.as_ref().map(|m| m[1].len());
        if let Some(indent) = indent {
            *indents.entry(line[..indent].chars().count()).or_default() += 1;
        }
        let parts = amount_line(line, account.and_then(|m| m.get(0)).map(|m| m.end()));
        if let Some(parts) = &parts {
            prefix_width = prefix_width.max(parts.prefix_width());
            num_width = num_width.max(parts.num_width());
        }
        lines.push((line, indent, parts));
    }

    let indent_width = indents
        .into_iter()
        .max_by_key(|&(_, count)| count)
        .map_or(0, |(width, _)| width);
    prefix_width = options
        .prefix_width
        .filter(|&n| n != 0)
        .unwrap_or(prefix_width);
    num_width = options.num_width.filter(|&n| n != 0).unwrap_or(num_width);

    let mut output = String::with_capacity(text.len());
    for (line, indent, amount) in lines {
        if indent.is_some() {
            spaces(&mut output, indent_width);
        }
        let indent_end = indent.unwrap_or(0);
        if let Some(amount) = amount {
            output.push_str(&amount.prefix[indent_end..]);
            let prefix_len =
                amount.prefix[indent_end..].chars().count() + indent.map_or(0, |_| indent_width);
            let num_len = amount.num_width();
            let padding = if let Some(column) = options.currency_column.filter(|&n| n != 0) {
                column.saturating_sub(prefix_len + num_len + 2).max(2)
            } else {
                prefix_width.saturating_sub(prefix_len) + num_width.saturating_sub(num_len) + 2
            };
            spaces(&mut output, padding);
            output.push_str(amount.number);
            output.push(' ');
            output.push_str(amount.rest);
        } else {
            output.push_str(&line[indent_end..]);
        }
        output.push('\n');
    }
    output
}

fn spaces(output: &mut String, count: usize) {
    output.extend(std::iter::repeat_n(' ', count));
}

/// Reasons a typed directive cannot be printed as ledger source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintError {
    /// The value exists at runtime and has no ledger literal.
    UnsupportedValue,
    /// Expanded number exceeds the ledger's input bound.
    NumberTooLong,
}

impl fmt::Display for PrintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedValue => "value has no ledger literal",
            Self::NumberTooLong => "number exceeds the ledger input bound",
        })
    }
}

impl std::error::Error for PrintError {}

/// Format a number for display at the currency's most common precision.
pub fn display_number(
    number: &Decimal,
    currency: &Currency,
    context: &DisplayContext,
) -> Result<String, DecimalError> {
    let precision = context.currencies.get(currency).unwrap_or(&context.default);
    let scale = precision
        .common()
        .map(|scale| usize::try_from(scale).map_err(|_| DecimalError::InvalidOperation))
        .transpose()?;
    let mut text = String::new();
    append_number(&mut text, number, context.commas, scale, 2_004_096)
        .map_err(|_| DecimalError::Limit)?;
    Ok(text)
}

fn append_number(
    out: &mut String,
    number: &Decimal,
    commas: bool,
    scale: Option<usize>,
    max_digits: usize,
) -> Result<(), PrintError> {
    let shown = number.to_string();
    let unsigned = shown.strip_prefix('-').unwrap_or(&shown);
    let (mantissa, exponent) = match unsigned.split_once('E') {
        Some((m, e)) => (
            m,
            e.parse::<i32>().expect("Decimal has an integer exponent"),
        ),
        None => (unsigned, 0),
    };
    let point = mantissa.find('.').unwrap_or(mantissa.len()) as i32 + exponent;
    let digits: Vec<_> = mantissa.bytes().filter(|&b| b != b'.').collect();
    let exact_scale = (digits.len() as i32 - point).max(0) as usize;
    let scale = scale.unwrap_or(exact_scale);
    let first = if number.is_zero() {
        point - 1
    } else {
        point.min(1) - 1
    };
    let end = point as i64 + scale as i64;
    if (end - i64::from(first)) as usize > max_digits {
        return Err(PrintError::NumberTooLong);
    }

    let digit_at = |i: i64| digits.get(i as usize).copied().unwrap_or(b'0');
    let mut rendered: Vec<_> = (i64::from(first)..end).map(digit_at).collect();
    if scale < exact_scale {
        let next = digit_at(end);
        let odd = (rendered.last().unwrap() - b'0') % 2 == 1;
        let tail_nonzero = digits[(end + 1).max(0) as usize..]
            .iter()
            .any(|&b| b != b'0');
        if next > b'5' || next == b'5' && (odd || tail_nonzero) {
            if let Some(index) = rendered.iter().rposition(|&digit| digit != b'9') {
                rendered[index] += 1;
                rendered[index + 1..].fill(b'0');
            } else {
                rendered.fill(b'0');
                rendered.insert(0, b'1');
            }
        }
    }

    if number.is_signed() {
        out.push('-');
    }
    let integer_width = rendered.len() - scale;
    for (i, digit) in rendered.into_iter().enumerate() {
        if i == integer_width {
            out.push('.');
        } else if commas && i > 0 && i < integer_width && (integer_width - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(char::from(digit));
    }
    Ok(())
}

fn quoted(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

struct Printer {
    out: String,
    commas: bool,
}
impl Printer {
    fn number(&mut self, number: &Decimal) -> Result<(), PrintError> {
        if number.exponent() > 0 {
            return self.positive_exponent(number);
        }
        if number.is_zero() && number.is_signed() {
            // A signed zero survives multiplication, but unary minus clears it.
            self.out.push('(');
            let sign = self.out.len();
            append_number(&mut self.out, number, false, None, 4096)?;
            self.out.remove(sign);
            self.out.push_str(" * -1)");
            return Ok(());
        }
        append_number(&mut self.out, number, self.commas, None, 4096)
    }

    fn positive_exponent(&mut self, number: &Decimal) -> Result<(), PrintError> {
        // Ledger literals have no exponent. Decimal arithmetic keeps a
        // positive exponent after rounding an integer to 28 digits.
        const PRECISION: usize = 28;
        let scale = number.exponent() as usize;
        let width = number.precision() as usize;
        let pad = PRECISION
            .checked_sub(width)
            .ok_or(PrintError::NumberTooLong)?;
        if PRECISION + scale > 4096 {
            return Err(PrintError::NumberTooLong);
        }
        self.out.push('(');
        if number.is_zero() {
            let integer = format!("1{}", "0".repeat(PRECISION + scale - 1));
            write!(self.out, "({integer} + 0) - ({integer} + 0)").unwrap();
            if number.is_signed() {
                self.out.push_str(") * -1");
                return Ok(());
            }
        } else {
            self.out.push('(');
            append_number(&mut self.out, number, false, None, 4096)?;
            self.out.extend(std::iter::repeat_n('0', pad));
            self.out.push_str(" + 0)");
            if pad > 0 {
                self.out.push_str(" / 1");
                self.out.extend(std::iter::repeat_n('0', pad));
            }
        }
        self.out.push(')');
        Ok(())
    }

    fn argument(&mut self, value: &Value) -> Result<(), PrintError> {
        let (number, currency) = match value {
            Value::Number(number) => (number, None),
            Value::Amount(amount) => (&amount.number, Some(&amount.currency)),
            _ => return self.value(value),
        };
        // Without a boundary, a negative argument can look like subtraction.
        self.out.push('(');
        self.number(number)?;
        self.out.push(')');
        if let Some(currency) = currency {
            write!(self.out, " {currency}").unwrap();
        }
        Ok(())
    }

    fn amount(&mut self, amount: &Amount) -> Result<(), PrintError> {
        self.number(&amount.number)?;
        write!(self.out, " {}", amount.currency).unwrap();
        Ok(())
    }

    fn partial_amount(&mut self, amount: &ParsedAmount) -> Result<(), PrintError> {
        if let Field::Known(number) = &amount.number {
            self.out.push(' ');
            self.number(number)?;
        }
        if let Field::Known(currency) = &amount.currency {
            write!(self.out, " {currency}").unwrap();
        }
        Ok(())
    }

    fn value(&mut self, value: &Value) -> Result<(), PrintError> {
        match value {
            Value::String(text) => quoted(&mut self.out, text),
            Value::Account(account) => write!(self.out, "{account}").unwrap(),
            Value::Currency(currency) => write!(self.out, "{currency}").unwrap(),
            Value::Number(number) => self.number(number)?,
            Value::Amount(amount) => self.amount(amount)?,
            Value::Date(date) => write!(self.out, "{date}").unwrap(),
            Value::Tag(tag) => write!(self.out, "#{tag}").unwrap(),
            Value::Bool(truth) => self.out.push_str(if *truth { "TRUE" } else { "FALSE" }),
            Value::Null => self.out.push_str("NULL"),
            Value::List(_) | Value::Tuple(_) | Value::Dict(_) | Value::Opaque { .. } => {
                return Err(PrintError::UnsupportedValue);
            }
        }
        Ok(())
    }

    fn metadata(&mut self, metadata: &Metadata, indent: &str) -> Result<(), PrintError> {
        for (key, value) in metadata.iter() {
            write!(self.out, "{indent}{key}:").unwrap();
            if !matches!(value, Value::Null) {
                self.out.push(' ');
                self.value(value)?;
            }
            self.out.push('\n');
        }
        Ok(())
    }

    fn suffix<'a>(
        &mut self,
        tags: impl Iterator<Item = &'a String>,
        links: impl Iterator<Item = &'a String>,
    ) {
        for tag in tags {
            write!(self.out, " #{tag}").unwrap();
        }
        for link in links {
            write!(self.out, " ^{link}").unwrap();
        }
    }

    fn cost(&mut self, cost: &CostSpec) -> Result<(), PrintError> {
        self.out.push_str(" {");
        // A hash requires a currency, so retain double braces for a bare total.
        let total_only = cost.currency == Field::Missing && cost.number_total.is_some();
        if total_only {
            self.out.push('{')
        }
        let start = self.out.len();
        if !total_only && let Field::Known(number) = &cost.number_per {
            self.number(number)?;
        }
        if let Some(total) = &cost.number_total {
            if self.out.len() > start {
                self.out.push(' ');
            }
            if !total_only {
                self.out.push('#');
            }
            if let Field::Known(number) = total {
                if !total_only {
                    self.out.push(' ');
                }
                self.number(number)?;
            }
        }
        if let Field::Known(currency) = &cost.currency {
            if self.out.len() > start {
                self.out.push(' ');
            }
            write!(self.out, "{currency}").unwrap();
        }
        if let Some(date) = cost.date {
            self.cost_separator(start);
            write!(self.out, "{date}").unwrap();
        }
        if let Some(label) = &cost.label {
            self.cost_separator(start);
            quoted(&mut self.out, label);
        }
        if cost.merge {
            self.cost_separator(start);
            self.out.push('*');
        }
        if total_only {
            self.out.push('}');
        }
        self.out.push('}');
        Ok(())
    }

    fn cost_separator(&mut self, start: usize) {
        if self.out.len() > start {
            self.out.push_str(", ");
        }
    }

    fn posting(&mut self, posting: &ParsedPosting) -> Result<(), PrintError> {
        self.out.push_str("  ");
        if let Some(flag) = posting.flag {
            write!(self.out, "{flag} ").unwrap();
        }
        write!(self.out, "{}", posting.account).unwrap();
        if let Field::Known(amount) = &posting.units {
            self.partial_amount(amount)?;
        }
        if let Some(cost) = &posting.cost {
            self.cost(cost)?;
        }
        if let Some(price) = &posting.price {
            let amount = match price {
                PriceSpec::Unit(amount) => {
                    self.out.push_str(" @");
                    amount
                }
                PriceSpec::Total(amount) => {
                    self.out.push_str(" @@");
                    amount
                }
            };
            self.partial_amount(amount)?;
        }
        self.out.push('\n');
        if let Some(meta) = &posting.meta {
            self.metadata(meta, "    ")?;
        }
        Ok(())
    }
}

/// Print a parsed directive as ledger source, with a final LF.
///
/// Use the display context's grouping setting. Keep each written precision
/// because changing it can change booking tolerance when the line is parsed.
pub fn print_directive(
    directive: &ParsedDirective,
    context: &DisplayContext,
) -> Result<String, PrintError> {
    let mut printer = Printer {
        out: format!("{} ", directive.date),
        commas: context.commas,
    };
    let out = &mut printer.out;
    match &directive.entry {
        Entry::Open {
            account,
            currencies,
            booking,
        } => {
            write!(out, "open {account}").unwrap();
            if let Some(currencies) = currencies {
                for (index, currency) in currencies.iter().enumerate() {
                    out.push(if index == 0 { ' ' } else { ',' });
                    write!(out, "{currency}").unwrap();
                }
            }
            if let Some(booking) = booking {
                out.push(' ');
                quoted(
                    out,
                    match booking {
                        Booking::Strict => "STRICT",
                        Booking::StrictWithSize => "STRICT_WITH_SIZE",
                        Booking::Fifo => "FIFO",
                        Booking::Lifo => "LIFO",
                        Booking::Hifo => "HIFO",
                        Booking::None => "NONE",
                        Booking::Average => "AVERAGE",
                    },
                );
            }
        }
        Entry::Close { account } => write!(out, "close {account}").unwrap(),
        Entry::Commodity { currency } => write!(out, "commodity {currency}").unwrap(),
        Entry::Balance {
            account,
            amount,
            tolerance,
            ..
        } => {
            write!(out, "balance {account} ").unwrap();
            printer.number(&amount.number)?;
            if let Some(tolerance) = tolerance {
                printer.out.push_str(" ~ ");
                printer.number(tolerance)?;
            }
            write!(printer.out, " {}", amount.currency).unwrap();
        }
        Entry::Pad {
            account,
            source_account,
        } => write!(out, "pad {account} {source_account}").unwrap(),
        Entry::Note {
            account,
            comment,
            tags,
            links,
        } => {
            write!(out, "note {account} ").unwrap();
            quoted(out, comment);
            printer.suffix(tags.iter(), links.iter());
        }
        Entry::Document {
            account,
            filename,
            tags,
            links,
        } => {
            write!(out, "document {account} ").unwrap();
            quoted(out, filename);
            printer.suffix(tags.iter(), links.iter());
        }
        Entry::Event {
            event_type,
            description,
        } => {
            out.push_str("event ");
            quoted(out, event_type);
            out.push(' ');
            quoted(out, description);
        }
        Entry::Price { currency, amount } => {
            write!(out, "price {currency} ").unwrap();
            printer.amount(amount)?;
        }
        Entry::Query { name, query_string } => {
            out.push_str("query ");
            quoted(out, name);
            out.push(' ');
            quoted(out, query_string);
        }
        Entry::Custom {
            custom_type,
            values,
        } => {
            out.push_str("custom ");
            quoted(out, custom_type);
            for arg in values {
                printer.out.push(' ');
                printer.argument(&arg.value)?;
            }
        }
        Entry::Transaction(txn) => {
            write!(out, "{} ", txn.flag).unwrap();
            if let Some(payee) = &txn.payee {
                quoted(out, payee);
                out.push(' ');
            }
            quoted(out, &txn.narration);
            printer.suffix(txn.tags.iter(), txn.links.iter());
            printer.out.push('\n');
            printer.metadata(&directive.meta, "  ")?;
            for posting in &txn.postings {
                printer.posting(posting)?;
            }
            return Ok(printer.out);
        }
    }
    printer.out.push('\n');
    printer.metadata(&directive.meta, "  ")?;
    Ok(printer.out)
}

/// A single replacement in the original ledger. Verify the hash before
/// applying the byte range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectiveEdit {
    /// Half-open byte range in the original file.
    pub range: Range<usize>,
    /// UTF-8 text to put in the range.
    pub new_text: String,
    /// SHA-256 of the complete original file, including invalid UTF-8.
    pub original_sha256: [u8; 32],
}

/// The index or source span does not identify a directive in this parse result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditError;

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("directive index or byte span is outside this parse result")
    }
}

impl std::error::Error for EditError {}

pub(crate) fn directive_range(
    parsed: &ParseResult,
    index: usize,
) -> Result<Range<usize>, EditError> {
    let span = parsed.directives.get(index).ok_or(EditError)?.span;
    let start = usize::try_from(span.start).map_err(|_| EditError)?;
    let end = usize::try_from(span.end).map_err(|_| EditError)?;
    if start >= end || end > parsed.tree.bytes.len() {
        return Err(EditError);
    }
    Ok(start..end)
}

pub(crate) fn edit(bytes: &[u8], range: Range<usize>, new_text: String) -> DirectiveEdit {
    DirectiveEdit {
        range,
        new_text,
        original_sha256: Sha256::digest(bytes).into(),
    }
}

pub(crate) fn line_ending(bytes: &[u8], start: usize) -> &str {
    let following = bytes[start..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map(|i| start + i);
    let preceding = || bytes[..start].iter().rposition(|&byte| byte == b'\n');
    if following
        .or_else(preceding)
        .is_some_and(|i| i > 0 && bytes[i - 1] == b'\r')
    {
        "\r\n"
    } else {
        "\n"
    }
}

pub(crate) fn edit_text(text: &str, ending: &str) -> String {
    let text = text.trim_end_matches(['\r', '\n']);
    if ending == "\r\n" {
        text.replace("\r\n", "\n").replace('\n', ending)
    } else {
        text.to_owned()
    }
}

/// Replace the indexed directive's source span with one directive's ledger text.
pub fn replace_directive(
    parsed: &ParseResult,
    index: usize,
    text: &str,
) -> Result<DirectiveEdit, EditError> {
    let range = directive_range(parsed, index)?;
    let bytes = &parsed.tree.bytes;
    let new_text = edit_text(text, line_ending(bytes, range.start));
    Ok(edit(bytes, range, new_text))
}

/// Delete a directive, moving its comments to column zero.
pub fn delete_directive(parsed: &ParseResult, index: usize) -> Result<DirectiveEdit, EditError> {
    let mut range = directive_range(parsed, index)?;
    let tree = &parsed.tree;
    let first = tree
        .lines
        .partition_point(|line| tree.tokens[line.tokens.end - 1].span.end as usize <= range.start);
    let mut comments = Vec::new();
    for line in &tree.lines[first..] {
        let tokens = &tree.tokens[line.tokens.clone()];
        if tokens[0].span.start as usize >= range.end
            && !(line.indented
                && tokens
                    .get(1)
                    .is_some_and(|t| t.kind == crate::Kind::Comment))
        {
            break;
        }
        if let Some(comment) = tokens.iter().find(|t| t.kind == crate::Kind::Comment) {
            comments.push(comment.span.start as usize..tokens.last().unwrap().span.end as usize);
        }
    }
    // Leave the last trailing comment and its line ending in the original bytes.
    if let Some(last) = comments.pop_if(|comment| comment.start >= range.end) {
        range.end = last.start;
    }
    let mut preserved = String::new();
    for comment in comments {
        preserved.push_str(std::str::from_utf8(&tree.bytes[comment]).map_err(|_| EditError)?);
    }
    Ok(edit(&tree.bytes, range, preserved))
}

/// Insert one directive's ledger text before the indexed directive.
/// Use the directive count to append to the end of the file.
pub fn insert_directive(
    parsed: &ParseResult,
    index: usize,
    text: &str,
) -> Result<DirectiveEdit, EditError> {
    let bytes = &parsed.tree.bytes;
    let at = if index == parsed.directives.len() {
        bytes.len()
    } else {
        directive_range(parsed, index)?.start
    };
    let ending = line_ending(bytes, at);
    let body = edit_text(text, ending);
    let needs_separator = index == parsed.directives.len() && at > 0 && bytes[at - 1] != b'\n';
    let new_text = if needs_separator {
        format!("{ending}{body}{ending}")
    } else {
        format!("{body}{ending}")
    };
    Ok(edit(bytes, at..at, new_text))
}
