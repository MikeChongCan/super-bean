//! Typed Beancount queries over a booked snapshot.
pub mod parser;
mod scalar;
use num_bigint::{BigInt, Sign};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use superbean_types::*;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: &'static str,
    /// Zero-based byte offset in the UTF-8 query.
    pub pos: usize,
    pub message: String,
}
impl Error {
    pub fn new(kind: &'static str, pos: usize, message: impl Into<String>) -> Self {
        Self {
            kind,
            pos,
            message: message.into(),
        }
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at byte {}: {}", self.kind, self.pos, self.message)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub datatype: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<QueryValue>>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryValue {
    Null,
    Bool(bool),
    Int(i64),
    BigInt(BigInt),
    Dec(Decimal),
    Str(String),
    Date(Date),
    /// Calendar months and days, kept separate for month-end arithmetic.
    /// The flag applies Monday on or before the shifted date (date_trunc week).
    Interval(i64, i64, bool),
    Set(BTreeSet<String>),
    List(Vec<V>),
    Dict(BTreeMap<String, V>),
    Amount(Amount),
    Position(Position),
    Inventory(Inventory),
    Cost(Cost),
    Entry(Arc<Directive>),
    Posting(Arc<Posting>),
    Booking(Booking),
    FrozenSet(BTreeSet<String>),
    OrderedDict(Vec<(String, V)>),
    Tuple(Vec<V>),
}
use QueryValue as V;
impl QueryValue {
    /// Python string form for object cells without a dedicated binding type.
    pub fn display(&self) -> String {
        render::string(self, false)
    }
    /// Runtime type. Use Column::datatype for the declared query type, including nullable columns.
    pub fn ty(&self) -> &'static str {
        match self {
            Self::Null => "NoneType",
            Self::Bool(_) => "bool",
            Self::Int(_) | Self::BigInt(_) => "int",
            Self::Dec(_) => "Decimal",
            Self::Str(_) => "str",
            Self::Date(_) => "date",
            Self::Interval(..) => "relativedelta",
            Self::Set(_) => "set",
            Self::FrozenSet(_) => "frozenset",
            Self::List(_) => "list",
            Self::Tuple(_) => "tuple",
            Self::Dict(_) | Self::OrderedDict(_) => "dict",
            Self::Amount(_) => "Amount",
            Self::Position(_) => "Position",
            Self::Cost(_) => "Cost",
            Self::Inventory(_) => "Inventory",
            Self::Entry(d) => match d.entry {
                Entry::Open { .. } => "Open",
                Entry::Close { .. } => "Close",
                Entry::Transaction(_) => "Transaction",
                _ => "object",
            },
            Self::Posting(_) => "Posting",
            Self::Booking(_) => "Booking",
        }
    }
    fn truth(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Int(n) => *n != 0,
            Self::BigInt(n) => n.sign() != Sign::NoSign,
            Self::Dec(d) => !d.is_zero(),
            Self::Str(s) => !s.is_empty(),
            Self::Interval(m, d, monday) => *m != 0 || *d != 0 || *monday,
            Self::Set(s) | Self::FrozenSet(s) => !s.is_empty(),
            Self::Tuple(l) | Self::List(l) => !l.is_empty(),
            Self::Dict(m) => !m.is_empty(),
            Self::OrderedDict(m) => !m.is_empty(),
            Self::Inventory(i) => i.iter().len() != 0,
            Self::Amount(a) => !a.number.is_zero(),
            _ => true,
        }
    }
}

mod compile;
mod eval;
mod ledger;
mod render;
mod select;
mod signatures;
mod tables;
pub use ledger::{Ledger, Period, execute, execute_with};
