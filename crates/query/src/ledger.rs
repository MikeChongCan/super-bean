use super::*;
use std::borrow::Cow;
use superbean_booking::{prices::PriceMap, summarize};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    pub open: Option<Date>,
    pub close: Option<Date>,
    pub close_at_end: bool,
    pub clear: bool,
}

/// Quote lookup uses the original snapshot. Period operations return a new view.
pub trait Ledger {
    fn price(&self, base: &Currency, quote: &Currency, date: Option<Date>) -> Option<Decimal>;
    fn period(
        &self,
        entries: &[Directive],
        period: Period,
        options: &Options,
    ) -> Result<Vec<Directive>>;
}
impl Ledger for PriceMap {
    fn price(&self, base: &Currency, quote: &Currency, date: Option<Date>) -> Option<Decimal> {
        self.get(base, quote, date).map(|(_, n)| n)
    }
    fn period(&self, entries: &[Directive], p: Period, o: &Options) -> Result<Vec<Directive>> {
        let mut data = Cow::Borrowed(entries);
        if let Some(start) = p.open {
            data = Cow::Owned(summarize::open_opt(&data, start, o)?.0)
        }
        if p.close.is_some() || p.close_at_end {
            data = Cow::Owned(summarize::close_opt(&data, p.close, o)?.0)
        }
        if p.clear {
            data = Cow::Owned(summarize::clear_opt(&data, None, o)?.0)
        }
        Ok(data.into_owned())
    }
}
impl From<DecimalError> for Error {
    fn from(e: DecimalError) -> Self {
        Self::new("ArithmeticError", 0, format!("{e:?}"))
    }
}

pub(super) struct Context<'a> {
    pub entries: &'a [Directive],
    pub options: &'a Options,
    pub today: Date,
    pub ledger: &'a dyn Ledger,
    pub opens: BTreeMap<&'a str, &'a Directive>,
    pub closes: BTreeMap<&'a str, &'a Directive>,
    pub commodities: BTreeMap<&'a str, &'a Directive>,
}
/// Execute one read-only BQL statement. The caller supplies a sorted, booked snapshot and today's date.
pub fn execute(sql: &str, entries: &[Directive], options: &Options, today: Date) -> Result<Output> {
    execute_with(sql, entries, options, today, &PriceMap::build(entries)?)
}
/// Use a reusable price map or a caller-supplied ledger service.
pub fn execute_with(
    sql: &str,
    entries: &[Directive],
    options: &Options,
    today: Date,
    ledger: &dyn Ledger,
) -> Result<Output> {
    let select = parser::parse(sql)?.select()?;
    let mut cx = Context {
        entries,
        options,
        today,
        ledger,
        opens: BTreeMap::new(),
        closes: BTreeMap::new(),
        commodities: BTreeMap::new(),
    };
    for d in entries {
        match &d.entry {
            Entry::Open { account, .. } => {
                cx.opens.entry(account.as_str()).or_insert(d);
            }
            Entry::Close { account } => {
                cx.closes.entry(account.as_str()).or_insert(d);
            }
            Entry::Commodity { currency } => {
                cx.commodities.insert(currency.as_str(), d);
            }
            _ => {}
        }
    }
    cx.select(&select, "postings")
}
