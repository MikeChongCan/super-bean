use crate::{Decimal, DecimalError};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt, sync::Arc};

macro_rules! name {
    ($ty:ident,$doc:literal) => {
        #[doc=$doc]
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $ty(Arc<str>);
        impl $ty {
            /// Original spelling with no normalization or policy checks.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl From<&str> for $ty {
            fn from(s: &str) -> Self {
                Self(s.into())
            }
        }
        impl From<String> for $ty {
            fn from(s: String) -> Self {
                Self(s.into())
            }
        }
        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}
name!(
    Currency,
    "Shared commodity symbol, including option and plugin symbols."
);
name!(
    Account,
    "Shared Unicode account name. Root policy belongs to the engine."
);
/// The maximum number of UTF-8 bytes in an account supplied by a ledger or plugin.
pub const MAX_ACCOUNT_BYTES: usize = 4096;
/// The maximum number of components in an account supplied by a ledger or plugin.
pub const MAX_ACCOUNT_DEPTH: usize = 256;
/// Diagnostic for an account beyond the supported size.
pub const ACCOUNT_SIZE_ERROR: &str = "account exceeds 256 components or 4096 UTF-8 bytes";

/// Check the limits shared by ledger and plugin accounts.
pub fn check_account_size(name: &str) -> Result<(), &'static str> {
    if name.len() > MAX_ACCOUNT_BYTES
        || (name.len() >= MAX_ACCOUNT_DEPTH && name.split(':').nth(MAX_ACCOUNT_DEPTH).is_some())
    {
        Err(ACCOUNT_SIZE_ERROR)
    } else {
        Ok(())
    }
}

impl Account {
    /// Components from root to leaf.
    pub fn components(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.split(':')
    }
    /// First component, independent of the configured roots.
    pub fn root(&self) -> &str {
        self.components().next().unwrap_or_default()
    }
    /// Account without its final component. A root has no parent.
    pub fn parent(&self) -> Option<Self> {
        self.0.rsplit_once(':').map(|(a, _)| a.into())
    }
}
/// Gregorian calendar date from 0001-01-01 through 9999-12-31.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "(u16,u8,u8)")]
pub struct Date(u16, u8, u8);
impl TryFrom<(u16, u8, u8)> for Date {
    type Error = &'static str;
    fn try_from((y, m, d): (u16, u8, u8)) -> Result<Self, Self::Error> {
        Self::new(y, m, d)
    }
}
impl Date {
    /// Reject impossible dates including day zero.
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, &'static str> {
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let last = match month {
            2 => 28 + u8::from(leap),
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => 0,
        };
        if (1..=9999).contains(&year) && (1..=last).contains(&day) {
            Ok(Self(year, month, day))
        } else {
            Err("invalid date")
        }
    }
    /// Year, month, day.
    pub fn ymd(self) -> (u16, u8, u8) {
        (self.0, self.1, self.2)
    }
}
impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.0, self.1, self.2)
    }
}

/// Explicit parser sentinel, distinct from an absent optional field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Field<T> {
    /// Requires interpolation or matching.
    Missing,
    /// Written or resolved value.
    Known(T),
}
/// Fully specified quantity.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Amount {
    /// Signed quantity.
    pub number: Decimal,
    /// Commodity of the quantity.
    pub currency: Currency,
}
/// Partially written amount.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedAmount {
    /// May be omitted independently.
    pub number: Field<Decimal>,
    /// May be omitted independently.
    pub currency: Field<Currency>,
}
/// Parsed cost before matching and interpolation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostSpec {
    /// Unit component before the hash.
    pub number_per: Field<Decimal>,
    /// Total component, absent without total notation.
    pub number_total: Option<Field<Decimal>>,
    /// Cost currency.
    pub currency: Field<Currency>,
    /// Explicit acquisition date.
    pub date: Option<Date>,
    /// Lot label.
    pub label: Option<String>,
    /// Requested merge, even if booking will reject it.
    pub merge: bool,
}
/// Booked per-unit lot cost.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cost {
    /// Price per unit.
    pub number: Decimal,
    /// Cost currency.
    pub currency: Currency,
    /// Acquisition date, absent for inferred units without an explicit date.
    pub date: Option<Date>,
    /// Lot label.
    pub label: Option<String>,
}
/// Units at a particular cost, or without cost.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// Signed balance.
    pub units: Amount,
    /// Lot identity together with the units currency.
    pub cost: Option<Cost>,
}
/// Effect on a single lot, including a crossing through zero.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MatchResult {
    /// No existing lot and zero units.
    Ignored,
    /// First nonzero balance.
    Created,
    /// Same direction, treating zero as nonnegative.
    Augmented,
    /// Opposite direction, including a sign change.
    Reduced,
}
/// Lots in insertion order. Closing and reopening a lot moves it to the end.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Position>")]
pub struct Inventory(Vec<Position>);
impl TryFrom<Vec<Position>> for Inventory {
    type Error = &'static str;
    fn try_from(v: Vec<Position>) -> Result<Self, Self::Error> {
        let mut keys = std::collections::HashSet::with_hasher(std::hash::BuildHasherDefault::<
            std::hash::DefaultHasher,
        >::default());
        for p in &v {
            if p.units.number.is_zero() || !keys.insert((&p.units.currency, &p.cost)) {
                return Err("invalid inventory lot");
            }
        }
        Ok(Self(v))
    }
}
impl Inventory {
    /// Live lots in deterministic order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Position> {
        self.0.iter()
    }
    /// Return the previous position and match kind. An arithmetic error changes nothing.
    pub fn add_amount(
        &mut self,
        units: Amount,
        cost: Option<Cost>,
    ) -> Result<(Option<Position>, MatchResult), DecimalError> {
        if let Some(i) = self
            .0
            .iter()
            .position(|p| p.units.currency == units.currency && p.cost == cost)
        {
            let prev = &self.0[i].units.number;
            let reduced = prev.is_signed() != (!units.number.is_zero() && units.number.is_signed());
            let n = prev.add(&units.number)?;
            let old = if n.is_zero() {
                self.0.remove(i)
            } else {
                std::mem::replace(
                    &mut self.0[i],
                    Position {
                        units: Amount { number: n, ..units },
                        cost,
                    },
                )
            };
            Ok((
                Some(old),
                if reduced {
                    MatchResult::Reduced
                } else {
                    MatchResult::Augmented
                },
            ))
        } else if units.number.is_zero() {
            Ok((None, MatchResult::Ignored))
        } else {
            self.0.push(Position { units, cost });
            Ok((None, MatchResult::Created))
        }
    }
    /// Add a position with the same semantics as adding its units and cost.
    pub fn add_position(
        &mut self,
        p: Position,
    ) -> Result<(Option<Position>, MatchResult), DecimalError> {
        self.add_amount(p.units, p.cost)
    }
}

/// Where a metadata assignment appears.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MetaSite {
    /// Ordinary directives replace in place.
    Directive,
    /// Transactions reject duplicates.
    Transaction,
    /// Postings reject duplicates.
    Posting,
}
/// Ordered unique keys. Source fields are stored separately.
#[derive(Clone, Default, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "Vec<(String,Value)>")]
pub struct Metadata(Vec<(String, Value)>);
impl TryFrom<Vec<(String, Value)>> for Metadata {
    type Error = &'static str;
    fn try_from(v: Vec<(String, Value)>) -> Result<Self, Self::Error> {
        let mut keys = BTreeSet::new();
        for (k, _) in &v {
            if !keys.insert(k) {
                return Err("duplicate metadata key");
            }
        }
        Ok(Self(v))
    }
}
impl Metadata {
    /// Insert in source order, returning the diagnostic code on a rejected duplicate.
    pub fn insert(
        &mut self,
        site: MetaSite,
        key: impl Into<String>,
        value: Value,
    ) -> Result<(), ErrorCode> {
        let key = key.into();
        if let Some((_, old)) = self.0.iter_mut().find(|(k, _)| k == &key) {
            if site != MetaSite::Directive {
                return Err(ErrorCode::DuplicateMetadata);
            }
            *old = value;
        } else {
            self.0.push((key, value))
        }
        Ok(())
    }
    /// Fields in their original order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Value)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }
    /// Replace all worker references before a snapshot outlives its load.
    pub fn freeze(&mut self) {
        for (_, v) in &mut self.0 {
            v.freeze()
        }
    }
    pub(crate) fn check_size(&self) -> Result<(), &'static str> {
        self.0.iter().try_for_each(|(_, value)| value.check_size())
    }
    pub(crate) fn clear(&mut self) {
        for (_, value) in std::mem::take(&mut self.0) {
            value.discard();
        }
    }
}
/// Typed metadata, including worker-local Python references.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Value {
    /// Literal text.
    String(String),
    /// Account reference.
    Account(Account),
    /// Commodity symbol.
    Currency(Currency),
    /// Exact decimal.
    Number(Decimal),
    /// Quantity with currency.
    Amount(Amount),
    /// Calendar date.
    Date(Date),
    /// Tag text.
    Tag(String),
    /// Truth value.
    Bool(bool),
    /// Explicit null.
    Null,
    /// Mutable Python sequence.
    List(Vec<Value>),
    /// Immutable Python sequence.
    Tuple(Vec<Value>),
    /// Ordered string keys.
    Dict(Metadata),
    /// Valid only in the worker for this load.
    Opaque {
        /// Worker object id.
        handle: u64,
        /// Snapshot representation.
        text: String,
    },
}

/// Maximum number of nested metadata containers. A scalar adds no depth.
pub const MAX_VALUE_DEPTH: usize = 16;

impl Value {
    /// Discard load-local handles while retaining their text.
    pub fn freeze(&mut self) {
        let mut pending = Vec::new();
        let mut value = self;
        loop {
            match value {
                Self::Opaque { text, .. } => *value = Self::String(std::mem::take(text)),
                Self::List(items) | Self::Tuple(items) => pending.extend(items),
                Self::Dict(fields) => pending.extend(fields.0.iter_mut().map(|(_, value)| value)),
                _ => {}
            }
            let Some(next) = pending.pop() else { break };
            value = next;
        }
    }

    pub(crate) fn check_size(&self) -> Result<(), &'static str> {
        let mut pending = Vec::new();
        let (mut value, mut depth) = (self, 0);
        loop {
            if depth == MAX_VALUE_DEPTH
                && matches!(value, Self::List(_) | Self::Tuple(_) | Self::Dict(_))
            {
                return Err("metadata exceeds 16 nested containers");
            }
            match value {
                Self::Account(account) => check_account_size(account.as_str())?,
                Self::List(items) | Self::Tuple(items) => {
                    pending.extend(items.iter().map(|item| (item, depth + 1)));
                }
                Self::Dict(fields) => {
                    pending.extend(fields.iter().map(|(_, field)| (field, depth + 1)));
                }
                _ => {}
            }
            let Some(next) = pending.pop() else {
                return Ok(());
            };
            (value, depth) = next;
        }
    }

    pub(crate) fn discard(self) {
        let mut pending = Vec::new();
        let mut value = self;
        loop {
            match value {
                Self::List(items) | Self::Tuple(items) => pending.extend(items),
                Self::Dict(fields) => pending.extend(fields.0.into_iter().map(|(_, value)| value)),
                _ => {}
            }
            let Some(next) = pending.pop() else { break };
            value = next;
        }
    }
}
use crate::ErrorCode;
