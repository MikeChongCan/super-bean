use crate::{Amount, Currency, Decimal};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
/// Account lot matching method.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Booking {
    /// Require an unambiguous match.
    Strict,
    /// Prefer an exact size.
    StrictWithSize,
    /// Oldest first.
    Fifo,
    /// Newest first.
    Lifo,
    /// Highest cost first.
    Hifo,
    /// No matching.
    None,
    /// Accepted option even when reduction fails.
    Average,
}
/// Which plugins to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProcessingMode {
    /// Standard pipeline.
    Default,
    /// Only explicitly requested plugins.
    Raw,
}
/// Width and precision distribution for a single currency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Precision {
    /// Reserve room for a sign.
    pub has_sign: bool,
    /// Maximum integer width.
    pub integer_max: i32,
    /// Counts by negative exponent.
    pub fractional_dist: BTreeMap<i32, u64>,
}
impl Default for Precision {
    fn default() -> Self {
        Self {
            has_sign: true,
            integer_max: 1,
            fractional_dist: BTreeMap::new(),
        }
    }
}
impl Precision {
    /// Most frequent precision, with ties going to more places.
    pub fn common(&self) -> Option<i32> {
        self.fractional_dist
            .iter()
            .max_by_key(|(k, v)| (*v, *k))
            .map(|(k, _)| *k)
    }
    /// Most fractional places seen.
    pub fn maximum(&self) -> Option<i32> {
        self.fractional_dist.keys().next_back().copied()
    }
    /// Include one exact number.
    pub fn observe(&mut self, n: &Decimal) {
        self.has_sign |= n.is_signed();
        self.integer_max = self.integer_max.max(n.precision() + n.exponent());
        let count = self.fractional_dist.entry(-n.exponent()).or_default();
        *count = count.saturating_add(1);
    }
}
/// Precision observations grouped by currency.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DisplayContext {
    /// Per-symbol observations.
    pub currencies: BTreeMap<Currency, Precision>,
    /// Numbers without a currency.
    pub default: Precision,
    /// Group thousands.
    pub commas: bool,
}
impl DisplayContext {
    /// Record a written amount before arithmetic changes its scale.
    pub fn observe(&mut self, a: &Amount) {
        self.currencies
            .entry(a.currency.clone())
            .or_default()
            .observe(&a.number)
    }
}
/// Effective ledger settings and the runtime options visible to plugins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    /// Ledger title.
    pub title: String,
    /// Operating currencies in declaration order.
    pub operating_currency: Vec<Currency>,
    /// Group thousands when formatting.
    pub render_commas: bool,
    /// Asset root.
    pub name_assets: String,
    /// Liability root.
    pub name_liabilities: String,
    /// Equity root.
    pub name_equity: String,
    /// Income root.
    pub name_income: String,
    /// Expense root.
    pub name_expenses: String,
    /// Opening balances under equity.
    pub account_previous_balances: String,
    /// Previous earnings under equity.
    pub account_previous_earnings: String,
    /// Previous conversions under equity.
    pub account_previous_conversions: String,
    /// Current earnings under equity.
    pub account_current_earnings: String,
    /// Current conversions under equity.
    pub account_current_conversions: String,
    /// Unrealized gains under equity.
    pub account_unrealized_gains: String,
    /// Optional rounding subaccount.
    pub account_rounding: Option<String>,
    /// Conversion placeholder.
    pub conversion_currency: Currency,
    /// Explicit precision overrides.
    pub display_precision: BTreeMap<Currency, Decimal>,
    /// Default tolerances including wildcard.
    pub inferred_tolerance_default: ToleranceMap,
    /// Multiplier for the least significant place.
    pub tolerance_multiplier: Decimal,
    /// Legacy options_map value, independent of tolerance_multiplier.
    pub inferred_tolerance_multiplier: Decimal,
    /// Include cost conversions.
    pub infer_tolerance_from_cost: bool,
    /// Document roots.
    pub documents: Vec<String>,
    /// Pipeline mode.
    pub plugin_processing_mode: ProcessingMode,
    /// Expose ledger directory to Python.
    pub insert_pythonpath: bool,
    /// Default booking method.
    pub booking_method: Booking,
    /// Multiline string limit.
    pub long_string_maxlines: i64,
    /// Use precise interpolation.
    pub use_precise_interpolation: bool,
    /// Accept legacy separator.
    pub allow_pipe_separator: bool,
    /// Permit legacy null sets.
    pub allow_deprecated_none_for_tags_and_links: bool,
    /// Entry filename if known.
    pub filename: Option<String>,
    /// Included files.
    pub include: Vec<String>,
    /// Declared commodities.
    pub commodities: BTreeSet<Currency>,
    /// Observed precision.
    pub dcontext: DisplayContext,
    /// Digest supplied by the loader.
    pub input_hash: String,
    /// Ordered module names and configuration strings.
    pub plugin: Vec<(String, Option<String>)>,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            title: "Beancount".into(),
            operating_currency: Default::default(),
            render_commas: Default::default(),
            name_assets: "Assets".into(),
            name_liabilities: "Liabilities".into(),
            name_equity: "Equity".into(),
            name_income: "Income".into(),
            name_expenses: "Expenses".into(),
            account_previous_balances: "Opening-Balances".into(),
            account_previous_earnings: "Earnings:Previous".into(),
            account_previous_conversions: "Conversions:Previous".into(),
            account_current_earnings: "Earnings:Current".into(),
            account_current_conversions: "Conversions:Current".into(),
            account_unrealized_gains: "Earnings:Unrealized".into(),
            account_rounding: Default::default(),
            conversion_currency: "NOTHING".into(),
            display_precision: Default::default(),
            inferred_tolerance_default: Default::default(),
            tolerance_multiplier: "0.5".parse().expect("literal"),
            inferred_tolerance_multiplier: "0.5".parse().expect("literal"),
            infer_tolerance_from_cost: Default::default(),
            documents: Default::default(),
            plugin_processing_mode: ProcessingMode::Default,
            insert_pythonpath: Default::default(),
            booking_method: Booking::Strict,
            long_string_maxlines: 64,
            use_precise_interpolation: Default::default(),
            allow_pipe_separator: Default::default(),
            allow_deprecated_none_for_tags_and_links: Default::default(),
            filename: Default::default(),
            include: Default::default(),
            commodities: Default::default(),
            dcontext: Default::default(),
            input_hash: Default::default(),
            plugin: Default::default(),
        }
    }
}

/// Insertion order is visible in metadata, plugin iteration and BQL entry IDs.
pub type ToleranceMap = indexmap::IndexMap<Currency, Decimal>;
