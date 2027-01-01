//! Single-file Beancount syntax. Parsing never reads files or resolves paths.
mod edit;
mod format;
mod lexer;
mod money;
mod settings;
use Field::{Known, Missing};
use Kind as K;
pub use edit::replace_changed_fields;
pub use format::*;
pub use lexer::{Kind, Line, Token, Tree, invalid_token, lex, symbol_name};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use superbean_types::*;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Expression nesting, capped at 64 for stack safety.
    pub depth: usize,
    /// Maximum tokens on a logical line and lines per directive.
    pub list_items: usize,
    /// Budget for materializing pushed tags, metadata and option snapshots.
    pub expansion_bytes: usize,
}
impl Limits {
    fn charge(&mut self, cost: usize) -> Fallible<()> {
        self.expansion_bytes = self.expansion_bytes.checked_sub(cost).ok_or_else(|| {
            self.expansion_bytes = 0;
            ErrorCode::Parser
        })?;
        Ok(())
    }
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: 48,
            list_items: 65536,
            expansion_bytes: 64 * 1024 * 1024,
        }
    }
}
#[derive(Debug)]
pub enum Declaration {
    Option(String, String),
    Include(String),
    Plugin(String, Option<String>),
    PushTag(String),
    PopTag(String),
    PushMeta(String, Value),
    PopMeta(String),
}
#[derive(Debug)]
pub struct Statement {
    pub source: Source,
    pub span: Span,
    pub declaration: Declaration,
}
/// Validate against the roots in force here, before diagnostic_index.
#[derive(Debug)]
pub struct AccountUse {
    pub account: Account,
    pub source: Source,
    pub roots: Arc<[String; 5]>,
    pub diagnostic_index: usize,
}
#[derive(Debug)]
pub struct ParseResult {
    pub tree: Tree,
    pub directives: Vec<ParsedDirective>,
    pub declarations: Vec<Statement>,
    pub diagnostics: Vec<Diagnostic>,
    pub accounts: Vec<AccountUse>,
    pub options: Options,
}
struct State {
    filename: Arc<str>,
    limits: Limits,
    roots: Arc<[String; 5]>,
    options: Options,
    diagnostics: Vec<Diagnostic>,
    accounts: Vec<AccountUse>,
    tags: BTreeMap<String, usize>,
    meta: BTreeMap<String, (usize, Vec<Value>)>,
    source_only: bool,
}
impl State {
    fn source(&self, line: u32) -> Source {
        Source::file(self.filename.clone(), line)
    }
    fn error(&mut self, line: u32, code: ErrorCode, msg: &str) {
        self.diagnostics.push(Diagnostic {
            code,
            source: self.source(line),
            severity: if code == ErrorCode::DeprecatedOption {
                Severity::Warning
            } else {
                Severity::Error
            },
            message: msg.into(),
            entry: None,
            plugin_class: None,
        });
    }
    fn pushed_tags(&mut self, transaction: bool) -> Fallible<BTreeSet<String>> {
        // Charge before cloning. A small stack repeated on many entries can
        // otherwise expand a short file into quadratic output.
        for tag in self.tags.keys() {
            self.limits.charge(tag.len() + size_of::<String>())?;
        }
        if transaction {
            for (key, (_, stack)) in &self.meta {
                let extra = match stack.last() {
                    Some(Value::String(s) | Value::Tag(s)) => s.len(),
                    _ => 0,
                };
                self.limits
                    .charge(size_of::<(String, Value)>() + key.len() + extra)?;
            }
        }
        Ok(if self.source_only {
            BTreeSet::new()
        } else {
            self.tags.keys().cloned().collect()
        })
    }
    fn inherited(&self) -> Vec<(String, Value)> {
        let mut v = self.meta.iter().collect::<Vec<_>>();
        v.sort_unstable_by_key(|(_, (i, _))| *i);
        v.into_iter()
            .filter_map(|(k, (_, vs))| Some((k.clone(), vs.last()?.clone())))
            .collect()
    }
}
#[derive(Clone, Copy)]
struct Lexeme<'a> {
    kind: Kind,
    s: &'a str,
    raw: &'a [u8],
    span: Span,
    line: u32,
}
struct Cursor<'a> {
    tokens: &'a [Lexeme<'a>],
    state: &'a mut State,
}
type Fallible<T> = Result<T, ErrorCode>;
const BAD: ErrorCode = ErrorCode::Syntax;
impl<'a> Cursor<'a> {
    fn line(&self) -> u32 {
        self.tokens[0].line
    }
    fn peek(&self) -> &'a str {
        self.tokens.first().map_or("", |t| t.s)
    }
    fn kind(&self) -> Option<Kind> {
        self.tokens.first().map(|t| t.kind)
    }
    fn take(&mut self) -> Fallible<&'a str> {
        let (t, rest) = self.tokens.split_first().ok_or(BAD)?;
        self.tokens = rest;
        Ok(t.s)
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.peek() == s {
            self.tokens = &self.tokens[1..];
            true
        } else {
            false
        }
    }
    fn need(&mut self, s: &str) -> Fallible<()> {
        self.eat(s).then_some(()).ok_or(BAD)
    }
    fn end(&self) -> Fallible<()> {
        self.tokens.is_empty().then_some(()).ok_or(BAD)
    }
    fn expect(&mut self, k: Kind) -> Fallible<&'a str> {
        if self.kind() == Some(k) {
            self.take()
        } else {
            Err(BAD)
        }
    }
    fn date(&mut self) -> Fallible<Date> {
        if let Some(K::Date(d)) = self.kind() {
            self.take()?;
            Ok(d)
        } else {
            Err(BAD)
        }
    }
    fn string(&mut self) -> Fallible<String> {
        let s = self.expect(K::String)?;
        let mut chars = s[1..s.len() - 1].chars();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            out.push(if c == '\\' {
                match chars.next().ok_or(BAD)? {
                    't' => '\t',
                    'n' => '\n',
                    'r' => '\r',
                    'f' => '\x0c',
                    'b' => '\x08',
                    x => x,
                }
            } else {
                c
            })
        }
        Ok(out)
    }
    fn account(&mut self) -> Fallible<Account> {
        let line = self.tokens.first().ok_or(BAD)?.line;
        if self.kind() == Some(K::Account) {
            check_account_size(self.peek()).map_err(|_| ErrorCode::InvalidAccount)?;
        }
        let account = Account::from(self.expect(K::Account)?);
        self.state.accounts.push(AccountUse {
            source: self.state.source(line),
            account: account.clone(),
            roots: self.state.roots.clone(),
            diagnostic_index: self.state.diagnostics.len(),
        });
        Ok(account)
    }
    fn flag(&mut self) -> Fallible<char> {
        let s = self.peek();
        if s.len() == 1 && (s.as_bytes()[0].is_ascii_uppercase() || "*!&#?%".contains(s)) {
            self.take()?;
            Ok(s.as_bytes()[0] as char)
        } else {
            Err(BAD)
        }
    }
    fn annotations(
        &mut self,
        tags: &mut BTreeSet<String>,
        links: &mut BTreeSet<String>,
    ) -> Fallible<()> {
        while let Some(k @ (K::Tag | K::Link)) = self.kind() {
            let set = if k == K::Tag { &mut *tags } else { &mut *links };
            set.insert(self.take()?[1..].into());
        }
        self.end()
    }
    fn key(&mut self) -> Fallible<String> {
        Ok(self.expect(K::Key)?.trim_end_matches(':').into())
    }
    fn value(&mut self, custom: bool) -> Fallible<ValueType> {
        let (value, dtype) = match self.kind() {
            Some(K::String) => (Value::String(self.string()?), "str"),
            Some(K::Account) => (Value::Account(self.account()?), "<AccountDummy>"),
            Some(K::Date(_)) => (Value::Date(self.date()?), "date"),
            Some(K::Tag) if !custom => (Value::Tag(self.take()?[1..].into()), "str"),
            Some(K::Currency) if !custom => (Value::Currency(self.currency()?), "str"),
            _ if self.eat("TRUE") => (Value::Bool(true), "bool"),
            _ if self.eat("FALSE") => (Value::Bool(false), "bool"),
            _ if !custom && (self.tokens.is_empty() || self.eat("NULL")) => {
                (Value::Null, "NoneType")
            }
            _ => {
                let number = self.expr(0, 0)?;
                if self.kind() == Some(K::Currency) {
                    let amount = Amount {
                        number,
                        currency: self.currency()?,
                    };
                    self.state.options.dcontext.observe(&amount);
                    (Value::Amount(amount), "Amount")
                } else {
                    (Value::Number(number), "Decimal")
                }
            }
        };
        Ok(ValueType {
            value,
            dtype: dtype.into(),
        })
    }
    fn header(&mut self, line: u32, reject: &mut bool) -> Fallible<Entry<ParsedPosting>> {
        let keyword = self.peek();
        let e = match keyword {
            "open" => {
                self.take()?;
                let account = self.account()?;
                let currencies = if self.kind() == Some(K::Currency) {
                    let mut cs = vec![self.currency()?];
                    while self.eat(",") {
                        cs.push(self.currency()?)
                    }
                    Some(cs)
                } else {
                    None
                };
                let booking = if self.kind() == Some(K::String) {
                    let name = self.string()?;
                    Some(settings::booking(&name).unwrap_or_else(|| {
                        self.state
                            .error(line, ErrorCode::Parser, "invalid booking method");
                        self.state.options.booking_method
                    }))
                } else {
                    None
                };
                Entry::Open {
                    account,
                    currencies,
                    booking,
                }
            }
            "close" => {
                self.take()?;
                Entry::Close {
                    account: self.account()?,
                }
            }
            "commodity" => {
                self.take()?;
                Entry::Commodity {
                    currency: self.currency()?,
                }
            }
            "balance" => {
                self.take()?;
                let account = self.account()?;
                let number = self.expr(0, 0)?;
                let tolerance = if self.eat("~") {
                    Some(self.expr(0, 0)?)
                } else {
                    None
                };
                let amount = Amount {
                    number,
                    currency: self.currency()?,
                };
                self.state.options.dcontext.observe(&amount);
                Entry::Balance {
                    account,
                    amount,
                    tolerance,
                    diff_amount: None,
                }
            }
            "pad" => {
                self.take()?;
                Entry::Pad {
                    account: self.account()?,
                    source_account: self.account()?,
                }
            }
            "price" => {
                self.take()?;
                let currency = self.currency()?;
                let amount = Amount {
                    number: self.expr(0, 0)?,
                    currency: self.currency()?,
                };
                self.state.options.dcontext.observe(&amount);
                Entry::Price { currency, amount }
            }
            "event" => {
                self.take()?;
                Entry::Event {
                    event_type: self.string()?,
                    description: self.string()?,
                }
            }
            "query" => {
                self.take()?;
                Entry::Query {
                    name: self.string()?,
                    query_string: self.string()?,
                }
            }
            "custom" => {
                self.take()?;
                let custom_type = self.string()?;
                let mut values = vec![];
                while !self.tokens.is_empty() {
                    values.push(self.value(true)?)
                }
                Entry::Custom {
                    custom_type,
                    values,
                }
            }
            "note" | "document" => {
                self.take()?;
                let account = self.account()?;
                let text = self.string()?;
                let mut tags = self.state.pushed_tags(false)?;
                let mut links = BTreeSet::new();
                self.annotations(&mut tags, &mut links)?;
                if keyword == "note" {
                    Entry::Note {
                        account,
                        comment: text,
                        tags,
                        links,
                    }
                } else {
                    Entry::Document {
                        account,
                        filename: text,
                        tags,
                        links,
                    }
                }
            }
            _ => {
                let flag = if self.eat("txn") { '*' } else { self.flag()? };
                let mut strings = vec![];
                while self.kind() == Some(K::String) || self.peek() == "|" {
                    if self.eat("|") {
                        if !self.state.options.allow_pipe_separator {
                            self.state.error(line, BAD, "pipe separator is deprecated")
                        }
                    } else {
                        strings.push(self.string()?);
                    }
                }
                let mut tags = self.state.pushed_tags(true)?;
                let mut links = BTreeSet::new();
                self.annotations(&mut tags, &mut links)?;
                *reject = strings.len() > 2;
                let narration = strings.pop().unwrap_or_default();
                Entry::Transaction(TransactionData {
                    flag,
                    payee: strings.pop(),
                    narration,
                    tags,
                    links,
                    postings: vec![],
                })
            }
        };
        self.end()?;
        Ok(e)
    }
}
#[derive(Default)]
struct Fields {
    values: Vec<(String, Value)>,
    indices: BTreeMap<String, usize>,
    explicit: BTreeSet<String>,
}
impl Fields {
    fn put(&mut self, k: String, v: Value, site: MetaSite) -> Result<(), (String, Value)> {
        if site != MetaSite::Directive
            && (!self.explicit.insert(k.clone())
                || site == MetaSite::Posting && matches!(k.as_str(), "filename" | "lineno"))
        {
            // The baseline tests object identity for repeated metadata.
            let same = self.indices.get(&k).is_some_and(|i| {
                let singleton = match &v {
                    Value::Null | Value::Bool(_) | Value::Account(_) => true,
                    Value::String(s) => {
                        s.is_empty() || s.chars().count() == 1 && s.chars().all(|c| c as u32 <= 255)
                    }
                    _ => false,
                };
                singleton && self.values[*i].1 == v
            });
            return if same { Ok(()) } else { Err((k, v)) };
        }
        if let Some(i) = self.indices.get(&k) {
            self.values[*i].1 = v
        } else {
            self.indices.insert(k.clone(), self.values.len());
            self.values.push((k, v))
        }
        Ok(())
    }
    fn finish(&mut self) -> Fallible<Metadata> {
        std::mem::take(self)
            .values
            .try_into()
            .map_err(|_| ErrorCode::DuplicateMetadata)
    }
}
fn body(
    c: &mut Cursor<'_>,
    entry: &mut Entry<ParsedPosting>,
    fields: &mut Fields,
    post: &mut Fields,
    late: &mut Vec<(ErrorCode, String)>,
) -> Fallible<()> {
    if c.kind() == Some(K::Key) {
        let k = c.key()?;
        let v = c.value(false)?.value;
        c.end()?;
        let (target, site) = match entry {
            Entry::Transaction(t) if !t.postings.is_empty() => (post, MetaSite::Posting),
            Entry::Transaction(_) => (fields, MetaSite::Transaction),
            _ => (fields, MetaSite::Directive),
        };
        if let Err((k, v)) = target.put(k, v, site) {
            let field = if site == MetaSite::Posting {
                "posting metadata field"
            } else {
                "metadata field on entry"
            };
            let value = match v {
                Value::String(s) => format!("'{s}'"),
                Value::Number(n) => format!("Decimal('{n}')"),
                other => format!("{other:?}"),
            };
            late.push((
                ErrorCode::DuplicateMetadata,
                format!("Duplicate {field}: KeyValue(key='{k}', value={value})"),
            ));
        }
    } else if let Entry::Transaction(t) = entry {
        if matches!(c.kind(), Some(K::Tag | K::Link)) {
            if t.postings.is_empty() {
                c.annotations(&mut t.tags, &mut t.links)?
            } else {
                c.annotations(&mut BTreeSet::new(), &mut BTreeSet::new())?;
                late.push((
                    ErrorCode::Parser,
                    "Tags or links after first posting".into(),
                ))
            }
        } else {
            if let Some(p) = t.postings.last_mut() {
                p.meta = Some(post.finish()?)
            }
            t.postings.push(c.posting()?);
        }
    } else {
        return Err(BAD);
    }
    Ok(())
}
fn tokens<'a>(tree: &'a Tree, line: &Line) -> Vec<Lexeme<'a>> {
    tree.tokens[line.tokens.clone()]
        .iter()
        .filter(|t| !matches!(t.kind, K::Space | K::Newline | K::Comment | K::Heading))
        .map(|t| Lexeme {
            kind: t.kind,
            line: t.line,
            span: t.span,
            raw: &tree.bytes[t.span.start as usize..t.span.end as usize],
            s: std::str::from_utf8(&tree.bytes[t.span.start as usize..t.span.end as usize])
                .unwrap_or("\u{fffd}"),
        })
        .collect()
}
fn report(c: &mut Cursor<'_>, code: ErrorCode, line: u32) {
    let code = if c.kind() == Some(K::Invalid) {
        ErrorCode::Lexer
    } else {
        code
    };
    let msg = match code {
        ErrorCode::Lexer => c.tokens.first().map_or_else(
            || "Invalid token".into(),
            |token| lexer::invalid_token(token.raw),
        ),
        ErrorCode::Parser => "inherited data limit exceeded".into(),
        ErrorCode::InvalidAccount => ACCOUNT_SIZE_ERROR.into(),
        ErrorCode::Decimal => "decimal operation failed".into(),
        _ => {
            let name = c.tokens.first().map_or_else(
                || "EOL".into(),
                |token| match token.kind {
                    K::Symbol => lexer::symbol_name(token.s).into(),
                    K::Date(_) => "DATE".into(),
                    K::Currency if token.s.len() == 1 => "CAPITAL".into(),
                    K::Keyword => token.s.to_ascii_uppercase(),
                    kind => format!("{kind:?}").to_ascii_uppercase(),
                },
            );
            format!("syntax error, unexpected {name}")
        }
    };
    c.state.error(
        c.tokens.first().map_or(line, |t| {
            t.line
                .saturating_add(t.s.bytes().filter(|b| *b == b'\n').count() as u32)
        }),
        code,
        &msg,
    )
}
/// Directives retain source order. Resolve relative Document filenames against
/// the containing file's parent in the engine, then normalize . and .. before
/// booking. Validate account uses with their captured roots in that layer too.
/// Options include display observations and ordered include and plugin lists.
pub fn parse(filename: &str, bytes: &[u8], limits: Limits) -> ParseResult {
    parse_with_scope(filename, bytes, limits, false)
}

/// Parse in source order with only annotations and metadata written on each directive.
pub fn parse_for_edit(filename: &str, bytes: &[u8], limits: Limits) -> ParseResult {
    parse_with_scope(filename, bytes, limits, true)
}

fn parse_with_scope(
    filename: &str,
    bytes: &[u8],
    limits: Limits,
    source_only: bool,
) -> ParseResult {
    let tree = lexer::lex(bytes);
    let options = Options {
        filename: Some(filename.into()),
        ..Default::default()
    };
    let mut state = State {
        filename: filename.into(),
        limits,
        roots: settings::roots(&options),
        options,
        diagnostics: vec![],
        accounts: vec![],
        tags: BTreeMap::new(),
        meta: BTreeMap::new(),
        source_only,
    };
    let mut directives = vec![];
    let mut declarations = vec![];
    let mut adjacent = false;
    for group in &tree.statements {
        let mut current = None;
        let mut fields = Fields::default();
        let mut post = Fields::default();
        let mut late = vec![];
        let mut reject = false;
        let mut broken = false;
        for i in group.clone() {
            let line = &tree.lines[i];
            let items = tokens(&tree, line);
            if items.is_empty() {
                if !line.indented
                    || !tree.tokens[line.tokens.clone()]
                        .iter()
                        .any(|t| t.kind == K::Comment)
                {
                    adjacent = false;
                    broken = true
                } else if current.is_none() || broken {
                    state.error(
                        tree.tokens[line.tokens.start].line,
                        BAD,
                        "syntax error, unexpected INDENT",
                    );
                }
                continue;
            }
            let mut items = items.as_slice();
            let mut indented = line.indented;
            if indented && matches!(items[0].kind, K::Date(_)) {
                if adjacent {
                    directives.pop();
                }
                let token = if adjacent { "DATE" } else { "INDENT" };
                state.error(
                    items[0].line,
                    BAD,
                    &format!("syntax error, unexpected {token}"),
                );
                indented = false;
            } else if !indented
                && !matches!(items[0].kind, K::Date(_) | K::Keyword)
                && let Some(pos) = items.iter().position(|t| matches!(t.kind, K::Date(_)))
            {
                let code = if items[0].kind == K::Invalid {
                    ErrorCode::Lexer
                } else {
                    BAD
                };
                if adjacent && code == ErrorCode::Lexer {
                    directives.pop();
                }
                let message = if code == ErrorCode::Lexer {
                    lexer::invalid_token(items[0].raw)
                } else {
                    "syntax error, unexpected token before date".into()
                };
                state.error(items[0].line, code, &message);
                items = &items[pos..];
            }
            let start = items[0];
            let last = items[items.len() - 1];
            let end_token = tree.tokens[line.tokens.end - 1];
            let eol = end_token
                .line
                .saturating_add(u32::from(end_token.kind == K::Newline));
            let span = Span {
                start: start.span.start,
                end: last.span.end,
            };
            let mut c = Cursor {
                tokens: items,
                state: &mut state,
            };
            if items.len() > limits.list_items {
                c.state.error(start.line, BAD, "token limit exceeded");
                current = None;
                break;
            }
            if !indented {
                if adjacent && start.kind == K::Invalid {
                    directives.pop();
                }
                adjacent = false;
                if matches!(start.kind, K::Date(_)) {
                    let Ok(date) = c.date() else { continue };
                    match c.header(start.line, &mut reject) {
                        Ok(entry) => {
                            if matches!(entry, Entry::Transaction(_)) && !source_only {
                                for (k, v) in c.state.inherited() {
                                    let _ = fields.put(k, v, MetaSite::Directive);
                                }
                            }
                            current = Some(ParsedDirective {
                                source: c.state.source(start.line),
                                span,
                                meta: Metadata::default(),
                                date,
                                entry,
                            })
                        }
                        Err(e) => {
                            report(&mut c, e, eol);
                            break;
                        }
                    }
                } else {
                    match c.declaration() {
                        Ok(declaration) => declarations.push(Statement {
                            source: c.state.source(start.line),
                            span,
                            declaration,
                        }),
                        Err(e) => report(&mut c, e, eol),
                    }
                }
            } else if !broken && let Some(d) = current.as_mut() {
                if i - group.start > limits.list_items {
                    c.state.error(start.line, BAD, "body limit exceeded");
                    current = None;
                    break;
                }
                if let Err(e) = body(&mut c, &mut d.entry, &mut fields, &mut post, &mut late) {
                    report(&mut c, e, eol);
                    current = None;
                    break;
                }
                d.span.end = span.end;
            } else {
                c.state
                    .error(start.line, BAD, "syntax error, unexpected INDENT");
                break;
            }
        }
        if let Some(mut d) = current {
            if let Entry::Transaction(t) = &mut d.entry
                && let Some(p) = t.postings.last_mut()
            {
                p.meta = post.finish().ok()
            }
            match fields.finish() {
                Ok(m) => d.meta = m,
                Err(code) => {
                    state.error(d.source.line as u32, code, "invalid metadata");
                    continue;
                }
            }
            for (code, message) in late {
                state.error(d.source.line as u32, code, &message);
            }
            if reject {
                state.error(
                    d.source.line as u32,
                    ErrorCode::Parser,
                    "Too many strings on transaction",
                );
                continue;
            }
            directives.push(d);
            adjacent = !broken;
        }
    }
    for _ in 0..state.tags.values().sum::<usize>() {
        state.error(0, ErrorCode::Parser, "Unbalanced pushed tag")
    }
    for _ in 0..state.meta.len() {
        state.error(0, ErrorCode::Parser, "Unbalanced metadata key")
    }
    for (currency, number) in &state.options.display_precision {
        let mut precision = Precision::default();
        precision.observe(number);
        state
            .options
            .dcontext
            .currencies
            .insert(currency.clone(), precision);
    }
    state.options.dcontext.commas = state.options.render_commas;
    ParseResult {
        tree,
        directives,
        declarations,
        options: state.options,
        diagnostics: state.diagnostics,
        accounts: state.accounts,
    }
}
