use super::*;
use std::fmt::Write;

mod ledger;

#[cfg(test)]
mod tests;

pub(super) fn string(v: &V, repr: bool) -> String {
    match v {
        V::Null => "None".into(),
        V::Bool(v) => match (*v, repr) {
            (true, true) => "True",
            (false, true) => "False",
            (true, false) => "TRUE",
            (false, false) => "FALSE",
        }
        .into(),
        V::Int(v) => v.to_string(),
        V::BigInt(v) => v.to_string(),
        V::Dec(v) if repr => format!("Decimal('{v}')"),
        V::Dec(v) => v.to_string(),
        V::Str(v) if repr => repr_text(v),
        V::Str(v) => v.clone(),
        V::Date(v) if repr => {
            let (y, m, d) = v.ymd();
            format!("datetime.date({y}, {m}, {d})")
        }
        V::Date(v) => v.to_string(),
        V::Interval(months, days, monday) => {
            let fields = [
                ("years", months / 12),
                ("months", months % 12),
                ("days", *days),
            ];
            let text = fields
                .into_iter()
                .filter(|(_, n)| *n != 0)
                .map(|(k, n)| format!("{k}={n:+}"))
                .chain(monday.then(|| "weekday=MO(-1)".to_owned()))
                .collect::<Vec<_>>()
                .join(", ");
            format!("relativedelta({text})")
        }
        V::Set(items) | V::FrozenSet(items) => {
            let frozen = matches!(v, V::FrozenSet(_));
            if items.is_empty() {
                return if frozen { "frozenset()" } else { "set()" }.into();
            }
            let items = items
                .iter()
                .map(|s| repr_text(s))
                .collect::<Vec<_>>()
                .join(", ");
            if frozen {
                format!("frozenset({{{items}}})")
            } else {
                format!("{{{items}}}")
            }
        }
        V::List(items) => format!("[{}]", repr_values(items)),
        V::Tuple(items) => format!(
            "({}{})",
            repr_values(items),
            if items.len() == 1 { "," } else { "" }
        ),
        V::Dict(items) => repr_dict(items.iter().map(|(k, v)| (k.as_str(), v))),
        V::OrderedDict(items) => repr_dict(items.iter().map(|(k, v)| (k.as_str(), v))),
        V::Amount(a) => format!("{} {}", a.number, a.currency),
        V::Cost(c) => format!(
            "Cost(number=Decimal('{}'), currency={}, date={}, label={})",
            c.number,
            repr_text(c.currency.as_str()),
            string(&c.date.map_or(V::Null, V::Date), true),
            c.label.as_deref().map_or_else(|| "None".into(), repr_text)
        ),
        V::Position(p) => position_string(p),
        V::Inventory(i) => {
            let mut lots: Vec<_> = i.iter().collect();
            lots.sort_by(|p, q| position_order(p, q));
            format!(
                "({})",
                lots.into_iter()
                    .map(position_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        V::Entry(e) => tables::entry_string(e),
        V::Posting(p) => tables::posting_string(p),
        V::Booking(booking) => {
            let name = booking_name(*booking);
            if repr {
                format!("<Booking.{name}: '{name}'>")
            } else {
                format!("Booking.{name}")
            }
        }
    }
}

pub(super) fn position_order(p: &Position, q: &Position) -> std::cmp::Ordering {
    repr_currency_rank(&p.units.currency)
        .cmp(&repr_currency_rank(&q.units.currency))
        .then_with(|| repr_cost_order(p.cost.as_ref(), q.cost.as_ref()))
        .then_with(|| p.units.number.cmp(&q.units.number))
}
fn repr_currency_rank(currency: &Currency) -> (usize, usize) {
    ["USD", "EUR", "JPY", "CAD", "GBP", "AUD", "NZD", "CHF"]
        .iter()
        .position(|&major| major == currency.as_str())
        .map_or((8, currency.as_str().chars().count()), |i| (i, 0))
}

fn repr_cost_order(a: Option<&Cost>, b: Option<&Cost>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let against_zero = |c: &Cost| {
        if c.number.is_zero() {
            Ordering::Equal
        } else if c.number.is_signed() {
            Ordering::Less
        } else {
            Ordering::Greater
        }
    };
    match (a, b) {
        (Some(a), Some(b)) => a.number.cmp(&b.number),
        (Some(a), None) => against_zero(a),
        (None, Some(b)) => against_zero(b).reverse(),
        (None, None) => Ordering::Equal,
    }
    .then_with(|| a.map(|c| &c.currency).cmp(&b.map(|c| &c.currency)))
}

fn position_string(p: &Position) -> String {
    let mut text = format!("{} {}", p.units.number, p.units.currency);
    if let Some(cost) = &p.cost {
        write!(text, " {{{} {}", cost.number, cost.currency).unwrap();
        if let Some(date) = cost.date {
            write!(text, ", {date}").unwrap();
        }
        if let Some(label) = cost.label.as_deref().filter(|s| !s.is_empty()) {
            write!(text, ", \"{label}\"").unwrap();
        }
        text.push('}');
    }
    text
}

pub(super) fn repr_text(text: &str) -> String {
    static NON_PRINTABLE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"[\p{C}\p{Z}]").unwrap());
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for c in text.chars() {
        match c {
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_ascii_control()
                || (!c.is_ascii() && NON_PRINTABLE.is_match(c.encode_utf8(&mut [0; 4]))) =>
            {
                let code = c as u32;
                match code {
                    0..=0xff => write!(out, "\\x{code:02x}").unwrap(),
                    0x100..=0xffff => write!(out, "\\u{code:04x}").unwrap(),
                    _ => write!(out, "\\U{code:08x}").unwrap(),
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn repr_values(items: &[V]) -> String {
    items
        .iter()
        .map(|item| string(item, true))
        .collect::<Vec<_>>()
        .join(", ")
}

fn repr_dict<'a>(items: impl Iterator<Item = (&'a str, &'a V)>) -> String {
    let body = items
        .map(|(k, v)| format!("{}: {}", repr_text(k), string(v, true)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{body}}}")
}

fn booking_name(booking: Booking) -> &'static str {
    match booking {
        Booking::Strict => "STRICT",
        Booking::StrictWithSize => "STRICT_WITH_SIZE",
        Booking::Fifo => "FIFO",
        Booking::Lifo => "LIFO",
        Booking::Hifo => "HIFO",
        Booking::None => "NONE",
        Booking::Average => "AVERAGE",
    }
}

impl Output {
    /// The printer can reject a directive even when querying the row succeeds.
    pub fn render(&self, context: &DisplayContext) -> Result<(String, String)> {
        if self.is_print() {
            for row in &self.rows {
                if let [V::Entry(d)] = row.as_slice()
                    && matches!(&d.entry, Entry::Custom { values, .. } if values.is_empty())
                {
                    return Err(Error::new("TypeError", 0, "custom values are None"));
                }
            }
            let text = ledger::print(&self.rows, context);
            return Ok((text.clone(), text));
        }
        Ok((self.text(context), self.csv(context)))
    }

    /// Render the result as the baseline's compact text table.
    pub fn text(&self, context: &DisplayContext) -> String {
        if self.is_print() {
            return ledger::print(&self.rows, context);
        }
        if self.rows.is_empty() {
            return String::new();
        }
        let cells = self.cells(context, false);
        let widths: Vec<_> = cells
            .iter()
            .map(|column| {
                column
                    .iter()
                    .map(|cell| width(cell))
                    .max()
                    .unwrap_or(0)
                    .max(1)
            })
            .collect();
        let header: Vec<_> = self
            .columns
            .iter()
            .zip(&widths)
            .map(|(column, &width)| {
                center(&column.name.chars().take(width).collect::<String>(), width)
            })
            .collect();
        let rule = widths
            .iter()
            .map(|&width| "-".repeat(width))
            .collect::<Vec<_>>();
        let mut out = format!("{}\n{}\n", header.join("  "), rule.join("  "));
        for row in 0..self.rows.len() {
            for (i, (column, &column_width)) in cells.iter().zip(&widths).enumerate() {
                if i != 0 {
                    out.push_str("  ");
                }
                let cell = &column[row];
                let pad = column_width.saturating_sub(width(cell));
                if self.columns[i].datatype == "int" {
                    spaces(&mut out, pad);
                    out.push_str(cell);
                } else {
                    out.push_str(cell);
                    spaces(&mut out, pad);
                }
            }
            out.push('\n');
        }
        out
    }

    /// Render the result as CSV with the baseline's CRLF line endings.
    pub fn csv(&self, context: &DisplayContext) -> String {
        if self.is_print() {
            return ledger::print(&self.rows, context);
        }
        let mut out = String::new();
        csv_record(&mut out, self.columns.iter().map(|c| c.name.as_str()));
        let cells = self.cells(context, true);
        for row in 0..self.rows.len() {
            csv_record(&mut out, cells.iter().map(|column| column[row].as_str()));
        }
        out
    }

    fn is_print(&self) -> bool {
        self.columns.len() == 1
            && self.columns[0].name == "ROW(*)"
            && self.columns[0].datatype == "object"
    }

    fn cells(&self, context: &DisplayContext, csv: bool) -> Vec<Vec<String>> {
        self.columns
            .iter()
            .enumerate()
            .map(|(i, column)| {
                let values: Vec<_> = self
                    .rows
                    .iter()
                    .map(|row| row.get(i).unwrap_or(&V::Null))
                    .collect();
                render_column(&column.datatype, &values, context, csv)
            })
            .collect()
    }
}

fn csv_record<'a>(output: &mut String, mut fields: impl ExactSizeIterator<Item = &'a str>) {
    let single = fields.len() == 1;
    for (i, field) in fields.by_ref().enumerate() {
        if i != 0 {
            output.push(',');
        }
        if (single && field.is_empty()) || field.contains([',', '"', '\r', '\n']) {
            output.push('"');
            for ch in field.chars() {
                if ch == '"' {
                    output.push('"');
                }
                output.push(ch);
            }
            output.push('"');
        } else {
            output.push_str(field);
        }
    }
    output.push_str("\r\n");
}

fn center(value: &str, n: usize) -> String {
    let padding = n.saturating_sub(width(value));
    let left = padding / 2 + (padding % 2) * (n % 2);
    format!("{}{value}{}", " ".repeat(left), " ".repeat(padding - left))
}

fn width(s: &str) -> usize {
    s.chars().count()
}
fn spaces(out: &mut String, count: usize) {
    out.extend(std::iter::repeat_n(' ', count));
}

fn render_column(ty: &str, values: &[&V], ctx: &DisplayContext, csv: bool) -> Vec<String> {
    match ty {
        "Decimal" => {
            let fit = DecimalFit::new(
                values.iter().filter_map(|v| match v {
                    V::Dec(n) => Some(n),
                    _ => None,
                }),
                false,
            );
            values
                .iter()
                .map(|v| match v {
                    V::Dec(n) => fit.format(n),
                    _ => String::new(),
                })
                .collect()
        }
        "Amount" => amounts(
            values.iter().map(|v| match v {
                V::Amount(a) => Some(AmountRef::from(a)),
                _ => None,
            }),
            ctx,
        ),
        "Position" => positions(
            values.iter().map(|v| match v {
                V::Position(p) => Some(p),
                _ => None,
            }),
            ctx,
        ),
        "Cost" => {
            let mut formatted = amounts(
                values.iter().map(|v| match v {
                    V::Cost(c) => Some(AmountRef::from(c)),
                    _ => None,
                }),
                ctx,
            );
            for (cell, value) in formatted.iter_mut().zip(values) {
                if let V::Cost(c) = value {
                    if let Some(date) = c.date {
                        write!(cell, ", {date}").unwrap();
                    }
                    if let Some(label) = &c.label {
                        write!(cell, ", \"{label}\"").unwrap();
                    }
                }
            }
            formatted
        }
        "Inventory" => inventories(values, ctx, csv),
        "set" | "Set" => values
            .iter()
            .map(|v| {
                let elements: Vec<_> = match v {
                    V::Set(items) | V::FrozenSet(items) => items.iter().cloned().collect(),
                    V::List(items) => items.iter().map(|v| string(v, false)).collect(),
                    _ => Vec::new(),
                };
                elements.join(if csv { "," } else { "  " })
            })
            .collect(),
        "Metadata" => values
            .iter()
            .map(|v| match v {
                V::Dict(items) => clean_meta(items.iter().map(|(k, v)| (k.as_str(), v))),
                V::OrderedDict(items) => clean_meta(items.iter().map(|(k, v)| (k.as_str(), v))),
                _ => String::new(),
            })
            .collect(),
        _ => values
            .iter()
            .map(|v| match (ty, v) {
                (_, V::Null) => String::new(),
                ("bool", V::Bool(b)) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
                (_, V::Bool(_)) => string(v, true),
                ("Booking", V::Booking(b)) => booking_name(*b).into(),
                _ => string(v, false),
            })
            .collect(),
    }
}

fn clean_meta<'a>(items: impl Iterator<Item = (&'a str, &'a V)>) -> String {
    repr_dict(
        items.filter(|(key, _)| !matches!(*key, "filename" | "lineno") && !key.starts_with("__")),
    )
}

#[derive(Default)]
struct DecimalFit {
    left: usize,
    right: usize,
}

impl DecimalFit {
    fn new<'a>(numbers: impl Iterator<Item = &'a Decimal>, reserve_sign: bool) -> Self {
        let mut fit = Self::default();
        for number in numbers {
            let text = number.to_string();
            let left =
                decimal_prefix(number, &text) + usize::from(reserve_sign && !number.is_signed());
            let places = number.exponent().saturating_neg().max(0) as usize;
            fit.left = fit.left.max(left);
            fit.right = fit.right.max(places + usize::from(places > 0));
        }
        fit
    }
    fn format(&self, number: &Decimal) -> String {
        let text = number.to_string();
        let left = self.left.saturating_sub(decimal_prefix(number, &text));
        let right = (self.left + self.right).saturating_sub(left + width(&text));
        format!("{}{text}{}", " ".repeat(left), " ".repeat(right))
    }
}

fn decimal_prefix(number: &Decimal, text: &str) -> usize {
    if number.exponent() < 0 {
        text.find(['.', 'E']).unwrap_or(text.len())
    } else {
        text.len()
    }
}

#[derive(Clone, Copy)]
struct AmountRef<'a> {
    number: &'a Decimal,
    currency: &'a Currency,
}

impl<'a> From<&'a Amount> for AmountRef<'a> {
    fn from(a: &'a Amount) -> Self {
        Self {
            number: &a.number,
            currency: &a.currency,
        }
    }
}
impl<'a> From<&'a Cost> for AmountRef<'a> {
    fn from(c: &'a Cost) -> Self {
        Self {
            number: &c.number,
            currency: &c.currency,
        }
    }
}

fn amounts<'a>(
    values: impl Iterator<Item = Option<AmountRef<'a>>>,
    ctx: &DisplayContext,
) -> Vec<String> {
    let values: Vec<_> = values.collect();
    let mut scales = BTreeMap::<&Currency, i32>::new();
    let mut currency_width = 0;
    for a in values.iter().flatten() {
        let digits = a.number.exponent().saturating_neg();
        scales
            .entry(a.currency)
            .and_modify(|s| *s = (*s).max(digits))
            .or_insert(digits);
        currency_width = currency_width.max(width(a.currency.as_str()));
    }
    for (currency, scale) in &mut scales {
        if let Some(common) = ctx
            .currencies
            .get(*currency)
            .unwrap_or(&ctx.default)
            .common()
        {
            *scale = common;
        }
    }
    let rounded: Vec<_> = values
        .iter()
        .map(|a| {
            a.map(|a| {
                let scale = i64::from(scales[a.currency]);
                let number = format!("1E{:+}", -scale)
                    .parse()
                    .ok()
                    .and_then(|unit| a.number.quantize(&unit).ok())
                    .unwrap_or_else(|| a.number.clone());
                (number, a.currency)
            })
        })
        .collect();
    let fit = DecimalFit::new(rounded.iter().flatten().map(|(n, _)| n), true);
    rounded
        .into_iter()
        .map(|a| {
            a.map_or_else(String::new, |(n, currency)| {
                let pad = currency_width - width(currency.as_str());
                format!("{} {currency}{}", fit.format(&n), " ".repeat(pad))
            })
        })
        .collect()
}

fn positions<'a>(
    values: impl Iterator<Item = Option<&'a Position>>,
    ctx: &DisplayContext,
) -> Vec<String> {
    let values: Vec<_> = values.collect();
    let mut units = amounts(
        values.iter().map(|p| p.map(|p| AmountRef::from(&p.units))),
        ctx,
    );
    let costs = amounts(
        values
            .iter()
            .map(|p| p.and_then(|p| p.cost.as_ref()).map(AmountRef::from)),
        ctx,
    );
    let cost_width = costs.iter().map(|s| width(s)).max().unwrap_or(0);
    if cost_width > 0 {
        for (cell, cost) in units.iter_mut().zip(costs) {
            if !cell.is_empty() {
                if cost.is_empty() {
                    spaces(cell, cost_width + 3);
                } else {
                    write!(cell, " {{{cost}}}").unwrap();
                }
            }
        }
    }
    units
}

fn inventories(values: &[&V], ctx: &DisplayContext, csv: bool) -> Vec<String> {
    let mut groups = BTreeMap::<&Currency, Vec<(usize, &Position)>>::new();
    for (row, value) in values.iter().enumerate() {
        if let V::Inventory(i) = value {
            for position in i.iter() {
                groups
                    .entry(&position.units.currency)
                    .or_default()
                    .push((row, position));
            }
        }
    }
    let mut cells: Vec<Vec<String>> = vec![Vec::new(); values.len()];
    for (_, mut group) in groups {
        group.sort_by(|(i, p), (j, q)| {
            i.cmp(j).then_with(|| {
                q.units
                    .number
                    .cmp(&p.units.number)
                    .then_with(|| {
                        p.cost
                            .as_ref()
                            .map(|c| &c.currency)
                            .cmp(&q.cost.as_ref().map(|c| &c.currency))
                    })
                    .then_with(|| {
                        q.cost
                            .as_ref()
                            .map(|c| &c.number)
                            .cmp(&p.cost.as_ref().map(|c| &c.number))
                    })
            })
        });
        let entries = positions(group.iter().map(|(_, p)| Some(*p)), ctx);
        let slot_width = entries.iter().map(|p| width(p)).max().unwrap_or(0);
        let positions = group.iter().map(|(row, _)| *row);
        let mut by_row: Vec<Vec<String>> = vec![Vec::new(); values.len()];
        for (row, entry) in positions.zip(entries) {
            by_row[row].push(entry);
        }
        let slots = by_row.iter().map(Vec::len).max().unwrap_or(0);
        for (cell, mut row) in cells.iter_mut().zip(by_row) {
            row.resize_with(slots, || " ".repeat(slot_width));
            cell.extend(row);
        }
    }
    cells
        .into_iter()
        .zip(values)
        .map(|(parts, value)| match value {
            V::Inventory(_) => parts.join(if csv { "," } else { "  " }),
            _ => String::new(),
        })
        .collect()
}
