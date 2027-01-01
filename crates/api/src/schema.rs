// One declaration for Rust records and the remote UniFFI derives.
use std::collections::HashMap;

records! {
    /// The decimal string preserves trailing zeros.
    pub struct Amount {
        pub number: String,
        pub currency: String,
    }

    pub struct Cost {
        pub number: String,
        pub currency: String,
        pub date: Option<String>,
        pub label: Option<String>,
    }

    pub struct Lot {
        pub units: Amount,
        pub cost: Option<Cost>,
    }

    pub struct BalanceRow {
        pub account: String,
        pub lots: Vec<Lot>,
    }

    pub struct MetadataItem {
        pub key: String,
        pub value: MetaValue,
    }

    pub struct Argument {
        pub dtype: String,
        pub value: MetaValue,
    }

    pub struct Posting {
        pub account: String,
        pub amount: Amount,
        pub cost: Option<Cost>,
        pub price: Option<Amount>,
        pub flag: Option<String>,
        pub metadata: Option<Vec<MetadataItem>>,
    }

    pub struct Transaction {
        pub flag: String,
        pub payee: Option<String>,
        pub narration: String,
        pub tags: Vec<String>,
        pub links: Vec<String>,
        pub postings: Vec<Posting>,
    }

    /// The source can omit either component of an amount.
    pub struct PartialAmount {
        pub number: Option<String>,
        pub currency: Option<String>,
    }

    /// Source cost spec. A total can be present without a number.
    pub struct ParsedCost {
        pub per: Option<String>,
        pub total: Option<TotalCost>,
        pub currency: Option<String>,
        pub date: Option<String>,
        pub label: Option<String>,
        pub merge: bool,
    }

    pub struct ParsedPrice {
        pub amount: PartialAmount,
        pub total: bool,
    }

    pub struct ParsedPosting {
        pub account: String,
        pub amount: Option<PartialAmount>,
        pub cost: Option<ParsedCost>,
        pub price: Option<ParsedPrice>,
        pub flag: Option<String>,
        pub metadata: Option<Vec<MetadataItem>>,
    }

    /// A posting with missing fields after booking. The index is zero-based.
    /// If booked is true, the matched lot already affects balances and only its
    /// price is incomplete.
    pub struct UnresolvedPosting {
        pub transaction_filename: String,
        pub transaction_line: i64,
        pub index: u64,
        pub booked: bool,
        pub posting: ParsedPosting,
    }

    pub struct ParsedTransaction {
        pub flag: String,
        pub payee: Option<String>,
        pub narration: String,
        pub tags: Vec<String>,
        pub links: Vec<String>,
        pub postings: Vec<ParsedPosting>,
    }

    /// Half-open byte offsets in the original file.
    pub struct ByteRange {
        pub start: u64,
        pub end: u64,
    }

    /// A booked directive. Its zero-based index belongs to this snapshot only.
    pub struct Directive {
        pub index: u64,
        pub filename: String,
        pub line: i64,
        pub range: Option<ByteRange>,
        pub generated: bool,
        pub date: String,
        pub metadata: Vec<MetadataItem>,
        pub kind: Kind,
    }

    /// Source-independent input for building, inserting or replacing a directive.
    pub struct Draft {
        pub date: String,
        pub metadata: Vec<MetadataItem>,
        pub kind: Kind,
    }

    /// Replace start..end in filename only if the original SHA-256 bytes match hash.
    pub struct Edit {
        pub filename: String,
        pub start: u64,
        pub end: u64,
        pub text: String,
        pub hash: Vec<u8>,
    }

    /// The related index is absent when the directive did not survive the pipeline.
    pub struct Diagnostic {
        pub filename: String,
        pub line: i64,
        pub severity: Severity,
        pub code: String,
        pub error_class: String,
        pub message: String,
        pub directive_index: Option<u64>,
    }

    pub struct Price {
        pub base: String,
        pub quote: String,
        pub date: String,
        pub rate: String,
    }

    pub struct Column {
        pub name: String,
        pub datatype: String,
    }

    pub struct Pair {
        pub key: String,
        pub value: Cell,
    }

    /// BQL values, column declarations and rendered output.
    pub struct Table {
        pub columns: Vec<Column>,
        pub rows: Vec<Vec<Cell>>,
        pub text: String,
        pub csv: String,
    }

    pub struct Plugin {
        pub module: String,
        pub config: Option<String>,
    }

    pub struct Precision {
        pub has_sign: bool,
        pub integer_max: i32,
        pub fractional_dist: HashMap<i32, u64>,
    }

    pub struct DisplayContext {
        pub currencies: HashMap<String, Precision>,
        pub default_precision: Precision,
        pub commas: bool,
    }

    /// Effective settings after loading the ledger.
    pub struct Options {
        pub title: String,
        pub operating_currency: Vec<String>,
        pub render_commas: bool,
        pub name_assets: String,
        pub name_liabilities: String,
        pub name_equity: String,
        pub name_income: String,
        pub name_expenses: String,
        pub account_previous_balances: String,
        pub account_previous_earnings: String,
        pub account_previous_conversions: String,
        pub account_current_earnings: String,
        pub account_current_conversions: String,
        pub account_unrealized_gains: String,
        pub account_rounding: Option<String>,
        pub conversion_currency: String,
        pub display_precision: HashMap<String, String>,
        pub inferred_tolerance_default: HashMap<String, String>,
        pub tolerance_multiplier: String,
        pub inferred_tolerance_multiplier: String,
        pub infer_tolerance_from_cost: bool,
        pub documents: Vec<String>,
        pub plugin_processing_mode: ProcessingMode,
        pub insert_pythonpath: bool,
        pub booking_method: Booking,
        pub long_string_maxlines: i64,
        pub use_precise_interpolation: bool,
        pub allow_pipe_separator: bool,
        pub allow_deprecated_none_for_tags_and_links: bool,
        pub filename: Option<String>,
        pub include: Vec<String>,
        pub commodities: Vec<String>,
        pub dcontext: DisplayContext,
        pub input_hash: String,
        pub plugin: Vec<Plugin>,
    }
}

enums! {
    pub enum TotalCost {
        Missing,
        Number { number: String },
    }

    pub enum Booking {
        Strict,
        StrictWithSize,
        Fifo,
        Lifo,
        Hifo,
        None,
        Average,
    }

    pub enum ProcessingMode {
        Default,
        Raw,
    }

    pub enum Severity {
        Warning,
        Error,
    }

    /// Insert before an index, replace its source range or remove that range.
    pub enum Operation {
        Insert { draft: Draft },
        Replace { draft: Draft },
        Delete,
    }

    /// All dated directive bodies. Balance differences are output only.
    pub enum Kind {
        Open {
            account: String,
            currencies: Option<Vec<String>>,
            booking: Option<Booking>,
        },
        Close {
            account: String,
        },
        Commodity {
            currency: String,
        },
        Balance {
            account: String,
            amount: Amount,
            tolerance: Option<String>,
            diff_amount: Option<Amount>,
        },
        Pad {
            account: String,
            source_account: String,
        },
        Note {
            account: String,
            comment: String,
            tags: Vec<String>,
            links: Vec<String>,
        },
        Document {
            account: String,
            filename: String,
            tags: Vec<String>,
            links: Vec<String>,
        },
        Event {
            event_type: String,
            description: String,
        },
        Price {
            currency: String,
            amount: Amount,
        },
        Query {
            name: String,
            query_string: String,
        },
        Custom {
            custom_type: String,
            values: Vec<Argument>,
        },
        Transaction {
            transaction: Transaction,
        },
        /// Source transaction before booking. Used in editable drafts.
        ParsedTransaction {
            transaction: ParsedTransaction,
        },
    }

    /// Metadata and custom argument values. Collections from plugins are read-only.
    pub enum MetaValue {
        Null,
        Text { value: String },
        Account { value: String },
        Currency { value: String },
        Number { value: String },
        Amount { value: Amount },
        Date { value: String },
        Tag { value: String },
        Bool { value: bool },
        Sequence { items: Vec<MetaValue> },
        Tuple { items: Vec<MetaValue> },
        Dict { items: Vec<MetadataItem> },
        Object { text: String },
    }

    /// Decimal numbers and arbitrary-sized integers use separate string variants.
    pub enum Cell {
        Null,
        Text { value: String },
        Number { value: String },
        Integer { value: String },
        Bool { value: bool },
        Date { value: String },
        Amount { value: Amount },
        Position { value: Lot },
        Inventory { lots: Vec<Lot> },
        Set { items: Vec<String> },
        Dict { items: Vec<Pair> },
        Sequence { items: Vec<Cell> },
        Object { text: String },
    }
}
