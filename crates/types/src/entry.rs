use crate::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

/// Location in a ledger or a plugin's synthetic input.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Source {
    /// Verbatim filename without path resolution.
    pub filename: Arc<str>,
    /// One-based for files. A worker may supply any signed line.
    pub line: i64,
    /// True for a plugin-generated location.
    pub generated: bool,
}
impl Source {
    /// File location.
    pub fn file(filename: impl Into<Arc<str>>, line: u32) -> Self {
        Self {
            filename: filename.into(),
            line: line.into(),
            generated: false,
        }
    }
    /// Synthetic location.
    pub fn plugin(filename: impl Into<Arc<str>>, line: i64) -> Self {
        Self {
            filename: filename.into(),
            line,
            generated: true,
        }
    }
}
/// Half-open byte offsets within the source file.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Span {
    /// First byte.
    pub start: u64,
    /// First byte after this item.
    pub end: u64,
}
/// Stable diagnostic category. Persist the text id, never the ordinal.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErrorCode {
    /// Invalid token.
    #[serde(rename = "lexer")]
    Lexer,
    /// Tokens in an invalid order.
    #[serde(rename = "syntax")]
    Syntax,
    /// Valid syntax with an invalid value or context.
    #[serde(rename = "parser")]
    Parser,
    /// Repeated transaction or posting key.
    #[serde(rename = "duplicate-metadata")]
    DuplicateMetadata,
    /// Invalid account name.
    #[serde(rename = "invalid-account")]
    InvalidAccount,
    /// Unknown or invalid option.
    #[serde(rename = "invalid-option")]
    InvalidOption,
    /// Deprecated option.
    #[serde(rename = "deprecated-option")]
    DeprecatedOption,
    /// Include failed.
    #[serde(rename = "include")]
    Include,
    /// Decimal operation failed.
    #[serde(rename = "decimal")]
    Decimal,
    /// Invalid cost.
    #[serde(rename = "cost")]
    Cost,
    /// Balancing currency could not be determined.
    #[serde(rename = "categorization")]
    Categorization,
    /// Lot matching failed.
    #[serde(rename = "booking")]
    Booking,
    /// No lot matches the reduction.
    #[serde(rename = "reduction")]
    Reduction,
    /// Missing amount could not be resolved.
    #[serde(rename = "interpolation")]
    Interpolation,
    /// A plugin reported a problem in the ledger.
    #[serde(rename = "plugin-check")]
    PluginCheck,
    /// Plugin failed.
    #[serde(rename = "plugin")]
    Plugin,
    /// No plugin runner.
    #[serde(rename = "plugin-unavailable")]
    PluginUnavailable,
    /// Document processing failed.
    #[serde(rename = "document")]
    Document,
    /// Padding failed.
    #[serde(rename = "pad")]
    Pad,
    /// Balance assertion failed.
    #[serde(rename = "balance")]
    Balance,
    /// Ledger validation failed.
    #[serde(rename = "validation")]
    Validation,
    /// Query failed.
    #[serde(rename = "query")]
    Query,
    /// Load cancelled.
    #[serde(rename = "cancelled")]
    Cancelled,
}
impl ErrorCode {
    /// Stable public diagnostic identifier.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Lexer => "lexer",
            Self::Syntax => "syntax",
            Self::Parser => "parser",
            Self::DuplicateMetadata => "duplicate-metadata",
            Self::InvalidAccount => "invalid-account",
            Self::InvalidOption => "invalid-option",
            Self::DeprecatedOption => "deprecated-option",
            Self::Include => "include",
            Self::Decimal => "decimal",
            Self::Cost => "cost",
            Self::Categorization => "categorization",
            Self::Booking => "booking",
            Self::Reduction => "reduction",
            Self::Interpolation => "interpolation",
            Self::PluginCheck => "plugin-check",
            Self::Plugin => "plugin",
            Self::PluginUnavailable => "plugin-unavailable",
            Self::Document => "document",
            Self::Pad => "pad",
            Self::Balance => "balance",
            Self::Validation => "validation",
            Self::Query => "query",
            Self::Cancelled => "cancelled",
        }
    }
    /// Baseline error class. The compat package and the comparison tool use it.
    pub const fn class(self) -> &'static str {
        match self {
            Self::Lexer => "LexerError",
            Self::Syntax => "ParserSyntaxError",
            Self::Parser
            | Self::DuplicateMetadata
            | Self::InvalidAccount
            | Self::InvalidOption
            | Self::Decimal
            | Self::Cost => "ParserError",
            Self::DeprecatedOption => "DeprecatedError",
            Self::Categorization => "CategorizationError",
            Self::Booking => "AmbiguousMatchError",
            Self::Reduction => "ReductionError",
            Self::Interpolation => "InterpolationError",
            Self::Document => "DocumentError",
            Self::Pad => "PadError",
            Self::Balance => "BalanceError",
            Self::Validation => "ValidationError",
            Self::Include
            | Self::PluginCheck
            | Self::Plugin
            | Self::PluginUnavailable
            | Self::Cancelled => "LoadError",
            Self::Query => "QueryError",
        }
    }
}
/// Diagnostic importance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    /// Non-fatal advisory.
    Warning,
    /// Invalid input or failed operation.
    Error,
}
/// Associated entry, including failures before booking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelatedEntry {
    /// Original input.
    Parsed(Box<ParsedDirective>),
    /// Resolved entry.
    Booked(Box<Directive>),
}
/// Reportable problem with its original location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Machine-readable category.
    pub code: ErrorCode,
    /// Error class chosen by a plugin. Overrides the class of the code.
    pub plugin_class: Option<Arc<str>>,
    /// Error or warning.
    pub severity: Severity,
    /// Where it occurred.
    pub source: Source,
    /// Human-readable detail.
    pub message: String,
    /// Entry at the time of failure if available.
    pub entry: Option<RelatedEntry>,
}
/// Parsed price before converting total to unit price.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PriceSpec {
    /// Single at sign.
    Unit(ParsedAmount),
    /// Double at sign.
    Total(ParsedAmount),
}
/// Parsed posting. Missing units differ from a partial amount.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedPosting {
    /// Target account.
    pub account: Account,
    /// Posting quantity.
    pub units: Field<ParsedAmount>,
    /// Lot information.
    pub cost: Option<CostSpec>,
    /// Optional transaction price.
    pub price: Option<PriceSpec>,
    /// Posting flag.
    pub flag: Option<char>,
    /// Posting fields, distinct from null.
    pub meta: Option<Metadata>,
    /// Absent on postings without metadata.
    pub source: Option<Source>,
    /// Original posting bytes.
    pub span: Span,
}
/// Booked posting with complete amounts.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Posting {
    /// Target account.
    pub account: Account,
    /// Posting quantity.
    pub units: Amount,
    /// Lot information.
    pub cost: Option<Cost>,
    /// Optional transaction price.
    pub price: Option<Amount>,
    /// Posting flag.
    pub flag: Option<char>,
    /// Posting fields, distinct from null.
    pub meta: Option<Metadata>,
    /// Absent on postings without metadata.
    pub source: Option<Source>,
    /// Original posting bytes.
    pub span: Option<Span>,
}
/// Transaction with one consistent posting type.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransactionData<P> {
    /// Transaction flag.
    pub flag: char,
    /// Optional payee, distinct from empty text.
    pub payee: Option<String>,
    /// Narration text.
    pub narration: String,
    /// Tag names.
    pub tags: BTreeSet<String>,
    /// Link names.
    pub links: BTreeSet<String>,
    /// Postings in transaction order.
    pub postings: Vec<P>,
}
/// Transaction before booking.
pub type ParsedTransaction = TransactionData<ParsedPosting>;
/// Transaction after booking.
pub type Transaction = TransactionData<Posting>;
/// Booked transaction.
pub type BookedTransaction = Transaction;
/// Booked posting.
pub type BookedPosting = Posting;
/// One typed custom argument.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ValueType {
    /// Argument.
    pub value: Value,
    /// Python type name, including custom types.
    pub dtype: String,
}
/// The twelve dated directive bodies.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Entry<P> {
    /// Start the account lifetime.
    Open {
        /// Affected account.
        account: Account,
        /// Allowed commodities in declaration order.
        currencies: Option<Vec<Currency>>,
        /// Account booking override.
        booking: Option<Booking>,
    },
    /// End the account lifetime.
    Close {
        /// Affected account.
        account: Account,
    },
    /// Declare a commodity.
    Commodity {
        /// Commodity symbol.
        currency: Currency,
    },
    /// Assert opening units.
    Balance {
        /// Affected account.
        account: Account,
        /// Expected units.
        amount: Amount,
        /// Explicit tolerance.
        tolerance: Option<Decimal>,
        /// Difference after validation.
        diff_amount: Option<Amount>,
    },
    /// Supply a balancing account.
    Pad {
        /// Affected account.
        account: Account,
        /// Other side of the adjustment.
        source_account: Account,
    },
    /// Account annotation.
    Note {
        /// Affected account.
        account: Account,
        /// Note text.
        comment: String,
        /// Tag names.
        tags: BTreeSet<String>,
        /// Link names.
        links: BTreeSet<String>,
    },
    /// Document association.
    Document {
        /// Affected account.
        account: Account,
        /// Document path.
        filename: String,
        /// Tag names.
        tags: BTreeSet<String>,
        /// Link names.
        links: BTreeSet<String>,
    },
    /// Dated event.
    Event {
        /// Event name.
        event_type: String,
        /// Event text.
        description: String,
    },
    /// Exchange rate.
    Price {
        /// Commodity symbol.
        currency: Currency,
        /// Quote for one unit.
        amount: Amount,
    },
    /// Named BQL statement.
    Query {
        /// Query name.
        name: String,
        /// Statement text.
        query_string: String,
    },
    /// User-defined directive.
    Custom {
        /// Directive name.
        custom_type: String,
        /// Typed arguments.
        values: Vec<ValueType>,
    },
    /// Transaction with parsed or booked postings.
    Transaction(TransactionData<P>),
}
/// Shared directive header and its typed body.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Dated<P, S> {
    /// File or plugin location.
    pub source: Source,
    /// Required on parsed directives.
    pub span: S,
    /// Ordered user metadata.
    pub meta: Metadata,
    /// Effective date.
    pub date: Date,
    /// Directive payload.
    pub entry: Entry<P>,
}
/// Directive before booking.
pub type ParsedDirective = Dated<ParsedPosting, Span>;
/// Directive after booking, possibly generated.
pub type Directive = Dated<Posting, Option<Span>>;
/// Booked directive.
pub type BookedDirective = Directive;
impl<P, S> Dated<P, S> {
    /// Baseline key. Use a stable sort so equal keys preserve include order.
    pub fn sort_key(&self) -> (Date, i8, i64) {
        let rank = match self.entry {
            Entry::Open { .. } => -2,
            Entry::Balance { .. } => -1,
            Entry::Document { .. } => 1,
            Entry::Close { .. } => 2,
            _ => 0,
        };
        (self.date, rank, self.source.line)
    }
}
macro_rules! freeze_entry {
    ($entry:ty) => {
        impl $entry {
            /// Check limits before using data returned by a plugin.
            pub fn check_input_sizes(&self) -> Result<(), (&Source, &'static str)> {
                let at_entry = |reason| (&self.source, reason);
                self.meta.check_size().map_err(at_entry)?;
                match &self.entry {
                    Entry::Open { account, .. }
                    | Entry::Close { account }
                    | Entry::Balance { account, .. }
                    | Entry::Note { account, .. }
                    | Entry::Document { account, .. } => {
                        check_account_size(account.as_str()).map_err(at_entry)?;
                    }
                    Entry::Pad {
                        account,
                        source_account,
                    } => {
                        check_account_size(account.as_str()).map_err(at_entry)?;
                        check_account_size(source_account.as_str()).map_err(at_entry)?;
                    }
                    Entry::Transaction(tx) => {
                        for posting in &tx.postings {
                            let at_posting =
                                |reason| (posting.source.as_ref().unwrap_or(&self.source), reason);
                            check_account_size(posting.account.as_str()).map_err(at_posting)?;
                            if let Some(meta) = &posting.meta {
                                meta.check_size().map_err(at_posting)?;
                            }
                        }
                    }
                    Entry::Custom { values, .. } => {
                        for arg in values {
                            arg.value.check_size().map_err(at_entry)?;
                        }
                    }
                    _ => {}
                }
                Ok(())
            }

            /// Clear a rejected plugin directive's values without using the call stack.
            pub fn discard_metadata(&mut self) {
                self.meta.clear();
                match &mut self.entry {
                    Entry::Transaction(tx) => {
                        for posting in &mut tx.postings {
                            if let Some(meta) = &mut posting.meta {
                                meta.clear();
                            }
                        }
                    }
                    Entry::Custom { values, .. } => {
                        for arg in std::mem::take(values) {
                            arg.value.discard();
                        }
                    }
                    _ => {}
                }
            }

            /// Discard worker handles in this directive and all its children.
            pub fn freeze(&mut self) {
                self.meta.freeze();
                match &mut self.entry {
                    Entry::Transaction(tx) => {
                        for p in &mut tx.postings {
                            if let Some(m) = &mut p.meta {
                                m.freeze()
                            }
                        }
                    }
                    Entry::Custom { values, .. } => {
                        for v in values {
                            v.value.freeze()
                        }
                    }
                    _ => {}
                }
            }
        }
    };
}
freeze_entry!(Directive);
freeze_entry!(ParsedDirective);
impl Diagnostic {
    /// Baseline error class.
    pub fn class(&self) -> &str {
        self.plugin_class
            .as_deref()
            .unwrap_or_else(|| self.code.class())
    }
    /// Remove worker references from related entries before saving a snapshot.
    pub fn freeze(&mut self) {
        match &mut self.entry {
            Some(RelatedEntry::Parsed(e)) => e.freeze(),
            Some(RelatedEntry::Booked(e)) => e.freeze(),
            None => {}
        }
    }
}
