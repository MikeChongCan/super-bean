use super::*;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Statement {
    Select(Select),
    Balances {
        summary: FromFilter,
        at: Option<Expr>,
        filter: Option<Expr>,
        pos: usize,
    },
    Journal {
        account: Option<String>,
        summary: FromFilter,
        at: Option<Expr>,
        pos: usize,
    },
    Print {
        summary: FromFilter,
        pos: usize,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Select {
    pub pos: usize,
    pub distinct: bool,
    pub targets: Vec<Target>,
    pub from: Option<Source>,
    pub summary: FromFilter,
    pub filter: Option<Expr>,
    pub group_by: Vec<Expr>,
    pub having: Option<Expr>,
    pub order_by: Vec<Order>,
    pub pivot_by: Vec<Expr>,
    pub limit: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Table { name: String, pos: usize },
    Subquery(Box<Select>),
    Print,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FromFilter {
    pub filter: Option<Expr>,
    pub open: Option<Date>,
    pub close: Option<Date>,
    pub close_at_end: bool,
    pub clear: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub expr: Expr,
    pub alias: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub expr: Expr,
    pub descending: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: usize,
    source: Option<(Arc<str>, usize)>,
    depth: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Star,
    Null,
    Bool(bool),
    Int(i64),
    BigInt(BigInt),
    Decimal(Decimal),
    String(String),
    Quoted(String),
    Date(Date),
    Column(String),
    List(Vec<Expr>),
    Call {
        name: String,
        args: Vec<Expr>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Between {
        expr: Box<Expr>,
        lower: Box<Expr>,
        upper: Box<Expr>,
    },
    Attribute {
        expr: Box<Expr>,
        name: String,
    },
    Subscript {
        expr: Box<Expr>,
        key: Box<Expr>,
    },
    Subquery(Box<Select>),
    Placeholder(String),
    Index(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Minus,
    Not,
    IsNull,
    IsNotNull,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Regex,
    NotRegex,
    In,
    NotIn,
    And,
    Or,
}

impl Expr {
    pub fn new(kind: ExprKind, pos: usize) -> Self {
        Self {
            kind,
            pos,
            source: None,
            depth: 1,
        }
    }

    pub fn name(&self) -> String {
        if let ExprKind::Column(name) = &self.kind {
            return name.clone();
        }
        if let Some((text, end)) = &self.source {
            return text[self.pos..*end].to_owned();
        }
        match &self.kind {
            ExprKind::Star => "*".to_owned(),
            ExprKind::Call { name, args } => {
                let args: Vec<_> = args.iter().map(Self::name).collect();
                format!("{name}({})", args.join(", "))
            }
            _ => String::new(),
        }
    }
}

impl Statement {
    pub fn select(self) -> Result<Select> {
        fn column(name: &str, pos: usize) -> Expr {
            Expr::new(ExprKind::Column(name.to_owned()), pos)
        }
        fn call(name: &str, args: Vec<Expr>, pos: usize) -> Expr {
            Expr::new(
                ExprKind::Call {
                    name: name.to_owned(),
                    args,
                },
                pos,
            )
        }
        fn target(expr: Expr, alias: Option<String>) -> Target {
            Target { expr, alias }
        }
        fn at_column(at: Option<&Expr>, name: &str, pos: usize) -> Expr {
            at.map_or_else(
                || column(name, pos),
                |at| {
                    call(
                        &at.name().to_ascii_lowercase(),
                        vec![column(name, pos)],
                        at.pos,
                    )
                },
            )
        }
        fn maxwidth(name: &str, size: i64, pos: usize) -> Target {
            target(
                call(
                    "maxwidth",
                    vec![column(name, pos), Expr::new(ExprKind::Int(size), pos)],
                    pos,
                ),
                Some(format!("MAXWIDTH({name}, {size})")),
            )
        }
        Ok(match self {
            Self::Select(select) => select,
            Self::Balances {
                summary,
                at,
                filter,
                pos,
            } => {
                let at_expr = at_column(at.as_ref(), "position", pos);
                let sort_key = call("account_sortkey", vec![column("account", pos)], pos);
                let alias = match &at {
                    Some(name) => format!("SUM({}(position))", name.name()),
                    None => "SUM((position))".to_owned(),
                };
                Select {
                    pos,
                    summary,
                    filter,
                    targets: vec![
                        target(column("account", pos), None),
                        target(call("sum", vec![at_expr], pos), Some(alias)),
                    ],
                    group_by: vec![column("account", pos), sort_key.clone()],
                    order_by: vec![Order {
                        expr: sort_key,
                        descending: false,
                    }],
                    ..Select::default()
                }
            }
            Self::Journal {
                account,
                summary,
                at,
                pos,
            } => {
                let filter = account.map(|regex| {
                    Expr::new(
                        ExprKind::Binary {
                            op: BinaryOp::Regex,
                            left: Box::new(column("account", pos)),
                            right: Box::new(Expr::new(ExprKind::String(regex), pos)),
                        },
                        pos,
                    )
                });
                Select {
                    pos,
                    summary,
                    filter,
                    targets: vec![
                        target(column("date", pos), None),
                        target(column("flag", pos), None),
                        maxwidth("payee", 48, pos),
                        maxwidth("narration", 80, pos),
                        target(column("account", pos), None),
                        target(
                            at_column(at.as_ref(), "position", pos),
                            at.as_ref().map(|at| format!("{}(position)", at.name())),
                        ),
                        target(
                            at_column(at.as_ref(), "balance", pos),
                            at.as_ref().map(|at| format!("{}(balance)", at.name())),
                        ),
                    ],
                    ..Select::default()
                }
            }
            Self::Print { summary, pos } => Select {
                pos,
                from: Some(Source::Print),
                summary,
                targets: vec![target(column("entry", pos), Some("ROW(*)".to_owned()))],
                ..Select::default()
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenKind {
    Word,
    Integer,
    Decimal,
    Date,
    String,
    Quoted,
    Table,
    Symbol(&'static str),
    Invalid,
    End,
}

#[derive(Clone, Copy, Debug)]
struct Token {
    kind: TokenKind,
    start: usize,
    end: usize,
}

impl Token {
    fn text(self, input: &str) -> &str {
        &input[self.start..self.end]
    }
}

fn is_word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_word_byte(byte: u8) -> bool {
    is_word_start(byte) || byte.is_ascii_digit()
}

fn scan(bytes: &[u8], start: usize, pred: impl Fn(u8) -> bool) -> usize {
    start
        + bytes[start..]
            .iter()
            .take_while(|byte| pred(**byte))
            .count()
}

fn quote_end(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    let mut offset = start + 1;
    let mut closing = None;
    while let Some(next) = bytes[offset..].iter().position(|byte| *byte == quote) {
        offset += next + 1;
        closing = Some(offset);
        if bytes.get(offset) != Some(&quote) {
            break;
        }
        offset += 1;
    }
    closing
}

fn lex(input: &str) -> Vec<Token> {
    use TokenKind::*;
    let bytes = input.as_bytes();
    let mut pos = 0;
    let mut tokens = Vec::new();
    while pos < bytes.len() {
        let start = pos;
        let byte = bytes[pos];
        if byte.is_ascii_whitespace()
            || byte >= 128 && input[pos..].starts_with(char::is_whitespace)
        {
            pos += input[pos..].chars().next().unwrap_or_default().len_utf8();
            continue;
        }
        if let Some(index) = input[pos..]
            .strip_prefix("/*")
            .and_then(|tail| tail.find("*/"))
        {
            pos += index + 4;
            continue;
        }
        let kind = match byte {
            b'#' => {
                pos += 1;
                if bytes.get(pos).is_some_and(|byte| is_word_start(*byte)) {
                    pos = scan(bytes, pos + 1, is_word_byte);
                }
                Table
            }
            b'\'' | b'"' => {
                if let Some(end) = quote_end(bytes, start, byte) {
                    pos = end;
                    if byte == b'\'' { String } else { Quoted }
                } else {
                    pos += 1;
                    Invalid
                }
            }
            _ if is_word_start(byte) => {
                pos = scan(bytes, start + 1, is_word_byte);
                Word
            }
            b'0'..=b'9' => {
                pos = scan(bytes, start + 1, |byte| byte.is_ascii_digit());
                let rest = &bytes[pos..];
                if pos - start == 4
                    && matches!(
                        rest,
                        [
                            b'-',
                            b'0'..=b'9',
                            b'0'..=b'9',
                            b'-',
                            b'0'..=b'9',
                            b'0'..=b'9',
                            ..
                        ]
                    )
                {
                    pos += 6;
                    Date
                } else if rest.first() == Some(&b'.') {
                    pos = scan(bytes, pos + 1, |byte| byte.is_ascii_digit());
                    Decimal
                } else {
                    Integer
                }
            }
            b'.' if bytes.get(pos + 1).is_some_and(u8::is_ascii_digit)
                && !tokens.last().is_some_and(|token: &Token| {
                    token.end == start && matches!(token.kind, Decimal | Date)
                }) =>
            {
                pos = scan(bytes, start + 2, |byte| byte.is_ascii_digit());
                Decimal
            }
            _ => {
                let (symbol, width) = match &bytes[pos..] {
                    [b'!', b'=', ..] => ("!=", 2),
                    [b'!', b'~', ..] => ("!~", 2),
                    [b'<', b'=', ..] => ("<=", 2),
                    [b'>', b'=', ..] => (">=", 2),
                    _ => match byte {
                        b'(' => ("(", 1),
                        b')' => (")", 1),
                        b'[' => ("[", 1),
                        b']' => ("]", 1),
                        b',' => (",", 1),
                        b'.' => (".", 1),
                        b';' => (";", 1),
                        b'+' => ("+", 1),
                        b'-' => ("-", 1),
                        b'*' => ("*", 1),
                        b'/' => ("/", 1),
                        b'%' => ("%", 1),
                        b'=' => ("=", 1),
                        b'<' => ("<", 1),
                        b'>' => (">", 1),
                        b'~' => ("~", 1),
                        _ => (
                            "",
                            input[pos..].chars().next().unwrap_or_default().len_utf8(),
                        ),
                    },
                };
                pos += width;
                if symbol.is_empty() {
                    Invalid
                } else {
                    Symbol(symbol)
                }
            }
        };
        tokens.push(Token {
            kind,
            start,
            end: pos,
        });
        if kind == Symbol(";") {
            break;
        }
    }
    tokens.push(Token {
        kind: End,
        start: pos,
        end: pos,
    });
    tokens
}

pub fn parse(input: &str) -> Result<Statement> {
    let tokens = lex(input);
    let mut parser = Parser {
        source: input.into(),
        tokens,
        index: 0,
        previous_end: 0,
        nested: 0,
    };
    let statement = parser.statement()?;
    if !parser.at(";") && parser.current().kind != TokenKind::End {
        return Err(parser.error("expected end of query"));
    }
    Ok(statement)
}

// Bound both parser recursion and the depth of the tree passed to the compiler.
const MAX_DEPTH: u16 = 96;

struct Parser {
    source: Arc<str>,
    tokens: Vec<Token>,
    index: usize,
    previous_end: usize,
    nested: u16,
}

impl Parser {
    fn current(&self) -> Token {
        self.tokens[self.index]
    }

    fn peek(&self, offset: usize) -> Token {
        self.tokens
            .get(self.index + offset)
            .copied()
            .unwrap_or_else(|| self.tokens[self.tokens.len() - 1])
    }

    fn bump(&mut self) -> Token {
        let token = self.current();
        if token.kind != TokenKind::End {
            self.index += 1;
            self.previous_end = token.end;
        }
        token
    }

    fn at_offset(&self, offset: usize, expected: &str) -> bool {
        let token = self.peek(offset);
        match token.kind {
            TokenKind::Word => {
                let word = token.text(&self.source).as_bytes();
                word.get(..expected.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(expected.as_bytes()))
                    && matches!(word.get(expected.len()), None | Some(b'_'))
            }
            TokenKind::Symbol(symbol) => symbol == expected,
            _ => false,
        }
    }

    fn at(&self, expected: &str) -> bool {
        self.at_offset(0, expected)
    }

    fn eat(&mut self, expected: &str) -> bool {
        if self.at(expected) {
            let token = self.current();
            if token.kind == TokenKind::Word && token.start + expected.len() < token.end {
                self.previous_end = token.start + expected.len();
                self.tokens[self.index].start = self.previous_end;
            } else {
                self.bump();
            }
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: &str) -> Result<()> {
        if self.eat(expected) {
            Ok(())
        } else {
            Err(self.error(format!("expected {expected}")))
        }
    }

    fn error(&self, message: impl Into<String>) -> Error {
        Error::new("ParseError", self.current().start, message)
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.nested == MAX_DEPTH {
            return Err(self.error("query is nested too deeply"));
        }
        self.nested += 1;
        let result = parse(self);
        self.nested -= 1;
        result
    }

    fn make(&self, kind: ExprKind, pos: usize, child_depth: u16) -> Result<Expr> {
        if child_depth >= MAX_DEPTH {
            return Err(Error::new(
                "ParseError",
                pos,
                "expression is nested too deeply",
            ));
        }
        Ok(Expr {
            kind,
            pos,
            source: Some((self.source.clone(), self.previous_end)),
            depth: child_depth + 1,
        })
    }

    fn statement(&mut self) -> Result<Statement> {
        let pos = self.current().start;
        if self.at("select") {
            self.select().map(Statement::Select)
        } else if self.eat("balances") {
            let at = self.at_function()?;
            let summary = self.summary_clause()?;
            let filter = self.where_filter()?;
            Ok(Statement::Balances {
                summary,
                at,
                filter,
                pos,
            })
        } else if self.eat("journal") {
            let account = if matches!(self.current().kind, TokenKind::String | TokenKind::Quoted) {
                Some(self.string()?.1)
            } else {
                None
            };
            let at = self.at_function()?;
            let summary = self.summary_clause()?;
            Ok(Statement::Journal {
                account,
                summary,
                at,
                pos,
            })
        } else if self.eat("print") {
            Ok(Statement::Print {
                summary: self.summary_clause()?,
                pos,
            })
        } else if self.source.is_empty() {
            Err(Error::new("IndexError", pos, "empty query"))
        } else {
            Err(self.error("expected SELECT, BALANCES, JOURNAL or PRINT"))
        }
    }

    fn select(&mut self) -> Result<Select> {
        let pos = self.current().start;
        self.expect("select")?;
        let distinct = self.eat("distinct");
        let targets = if self.at("*") {
            let token = self.bump();
            vec![Target {
                expr: self.make(ExprKind::Star, token.start, 0)?,
                alias: None,
            }]
        } else {
            self.list(Self::target)?
        };
        let (from, summary) = self.source()?;
        let filter = self.where_filter()?;
        let (group_by, having) = if self.eat("group") {
            self.expect("by")?;
            let group_by = self.list(Self::grouping)?;
            let having = self.eat("having").then(|| self.expr()).transpose()?;
            (group_by, having)
        } else {
            (Vec::new(), None)
        };
        let order_by = if self.eat("order") {
            self.expect("by")?;
            self.list(Self::order)?
        } else {
            Vec::new()
        };
        let pivot_by = if self.eat("pivot") {
            self.expect("by")?;
            let first = self.pivot_column()?;
            self.expect(",")?;
            vec![first, self.pivot_column()?]
        } else {
            Vec::new()
        };
        let limit = self.eat("limit").then(|| self.index_value()).transpose()?;
        Ok(Select {
            pos,
            distinct,
            targets,
            from,
            summary,
            filter,
            group_by,
            having,
            order_by,
            pivot_by,
            limit,
        })
    }

    fn target(&mut self) -> Result<Target> {
        let expr = self.expr()?;
        let alias = self.eat("as").then(|| self.identifier()).transpose()?;
        Ok(Target { expr, alias })
    }

    fn at_function(&mut self) -> Result<Option<Expr>> {
        if self.eat("at") {
            let pos = self.current().start;
            Ok(Some(Expr::new(ExprKind::Column(self.identifier()?), pos)))
        } else {
            Ok(None)
        }
    }

    fn where_filter(&mut self) -> Result<Option<Expr>> {
        self.eat("where").then(|| self.expr()).transpose()
    }

    fn source(&mut self) -> Result<(Option<Source>, FromFilter)> {
        if !self.eat("from") {
            return Ok((None, FromFilter::default()));
        }
        let token = self.current();
        let source = if token.kind == TokenKind::Table {
            self.bump();
            Source::Table {
                name: token.text(&self.source)[1..].to_owned(),
                pos: token.start,
            }
        } else if let Some(name) = self.quoted_identifier(token) {
            self.bump();
            Source::Table {
                name,
                pos: token.start,
            }
        } else if self.at("(") && self.at_offset(1, "select") {
            self.bump();
            let select = self.nested(Self::select)?;
            self.expect(")")?;
            Source::Subquery(Box::new(select))
        } else {
            return Ok((None, self.after_from()?));
        };
        Ok((Some(source), FromFilter::default()))
    }

    fn summary_clause(&mut self) -> Result<FromFilter> {
        if self.eat("from") {
            self.after_from()
        } else {
            Ok(FromFilter::default())
        }
    }

    fn after_from(&mut self) -> Result<FromFilter> {
        let filter = if self.at("open") || self.at("close") || self.at("clear") {
            None
        } else {
            Some(self.expr()?)
        };
        let open = if self.eat("open") {
            self.expect("on")?;
            Some(self.date()?)
        } else {
            None
        };
        let has_close = self.eat("close");
        let close = if has_close && self.peek(1).kind == TokenKind::Date && self.eat("on") {
            Some(self.date()?)
        } else {
            None
        };
        let clear = self.eat("clear");
        Ok(FromFilter {
            filter,
            open,
            close,
            close_at_end: has_close && close.is_none(),
            clear,
        })
    }

    fn order(&mut self) -> Result<Order> {
        let expr = self.grouping()?;
        let descending = self.eat("desc");
        if !descending {
            self.eat("asc");
        }
        Ok(Order { expr, descending })
    }

    fn grouping(&mut self) -> Result<Expr> {
        if self
            .current()
            .text(&self.source)
            .starts_with(|c: char| c.is_ascii_digit())
        {
            self.ordinal()
        } else {
            self.expr()
        }
    }

    fn pivot_column(&mut self) -> Result<Expr> {
        let pos = self.current().start;
        if self
            .current()
            .text(&self.source)
            .starts_with(|c: char| c.is_ascii_digit())
        {
            self.ordinal()
        } else {
            let name = self.identifier()?;
            self.make(ExprKind::Column(name), pos, 0)
        }
    }

    fn ordinal(&mut self) -> Result<Expr> {
        let pos = self.current().start;
        let value = usize::try_from(self.index_value()?).unwrap_or(usize::MAX);
        self.make(ExprKind::Index(value), pos, 0)
    }

    fn index_value(&mut self) -> Result<u64> {
        let token = self.current();
        let digits = token.text(&self.source);
        if token.kind != TokenKind::Integer {
            let digit_count = digits.bytes().take_while(u8::is_ascii_digit).count();
            return Err(Error::new(
                "ParseError",
                token.start + digit_count,
                "expected an unsigned integer",
            ));
        }
        self.check_integer_length(token)?;
        let value = digits.parse().unwrap_or(u64::MAX);
        self.bump();
        Ok(value)
    }

    fn check_integer_length(&self, token: Token) -> Result<()> {
        if token.end - token.start > scalar::MAX_INT_INPUT_DIGITS {
            return Err(Error::new(
                "ValueError",
                token.start,
                "integer exceeds 4300 digits",
            ));
        }
        Ok(())
    }

    fn date(&mut self) -> Result<Date> {
        let token = self.current();
        if token.kind != TokenKind::Date {
            return Err(self.error("expected a date in YYYY-MM-DD form"));
        }
        self.bump();
        let text = token.text(&self.source);
        let year = text[..4].parse().unwrap_or_default();
        let month = text[5..7].parse().unwrap_or_default();
        let day = text[8..].parse().unwrap_or_default();
        Date::new(year, month, day)
            .map_err(|message| Error::new("ValueError", token.start, message))
    }

    fn list<T>(&mut self, parse: impl Fn(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let mut items = vec![parse(self)?];
        while self.eat(",") {
            items.push(parse(self)?);
        }
        Ok(items)
    }

    fn identifier(&mut self) -> Result<String> {
        let token = self.current();
        let name = match token.kind {
            TokenKind::Word => {
                let text = token.text(&self.source).to_ascii_lowercase();
                if matches!(
                    text.as_str(),
                    "select"
                        | "distinct"
                        | "from"
                        | "where"
                        | "group"
                        | "by"
                        | "having"
                        | "order"
                        | "asc"
                        | "desc"
                        | "pivot"
                        | "limit"
                        | "print"
                        | "balances"
                        | "journal"
                        | "create"
                        | "table"
                        | "using"
                        | "insert"
                        | "into"
                        | "as"
                        | "and"
                        | "or"
                        | "not"
                        | "in"
                        | "is"
                        | "true"
                        | "false"
                ) {
                    return Err(Error::new(
                        "ParseError",
                        token.end,
                        format!("{text} is a reserved word"),
                    ));
                }
                text
            }
            _ => self
                .quoted_identifier(token)
                .ok_or_else(|| self.error("expected an identifier"))?,
        };
        self.bump();
        Ok(name)
    }

    fn quoted_identifier(&self, token: Token) -> Option<String> {
        if token.kind == TokenKind::Quoted && token.end - token.start > 2 {
            let raw = token.text(&self.source);
            Some(raw[1..raw.len() - 1].replace("\"\"", "\""))
        } else {
            None
        }
    }

    fn string(&mut self) -> Result<(Token, String)> {
        let token = self.current();
        if !matches!(token.kind, TokenKind::String | TokenKind::Quoted) {
            return Err(self.error("expected a quoted string"));
        }
        let raw = token.text(&self.source);
        let value = &raw[1..raw.len() - 1];
        if token.kind == TokenKind::Quoted
            && let Some(index) = value.find('"')
        {
            return Err(Error::new(
                "ParseError",
                token.start + index + 2,
                "unexpected quote",
            ));
        }
        let value = value.to_owned();
        self.bump();
        Ok((token, value))
    }

    fn expr(&mut self) -> Result<Expr> {
        self.chain(Self::conjunction, &[("or", BinaryOp::Or)])
    }

    fn conjunction(&mut self) -> Result<Expr> {
        self.chain(Self::negation, &[("and", BinaryOp::And)])
    }

    fn negation(&mut self) -> Result<Expr> {
        let pos = self.current().start;
        if !self.eat("not") {
            return self.comparison();
        }
        let expr = self.nested(Self::negation)?;
        let depth = expr.depth;
        self.make(
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr: Box::new(expr),
            },
            pos,
            depth,
        )
    }

    fn comparison(&mut self) -> Result<Expr> {
        use BinaryOp::*;
        let pos = self.current().start;
        let left = self.sum()?;
        if self.eat("is") {
            let not = self.eat("not");
            self.expect("null")?;
            let op = if not {
                UnaryOp::IsNotNull
            } else {
                UnaryOp::IsNull
            };
            let depth = left.depth;
            return self.make(
                ExprKind::Unary {
                    op,
                    expr: Box::new(left),
                },
                pos,
                depth,
            );
        }
        if self.eat("between") {
            let lower = self.sum()?;
            self.expect("and")?;
            let upper = self.sum()?;
            let depth = left.depth.max(lower.depth).max(upper.depth);
            return self.make(
                ExprKind::Between {
                    expr: Box::new(left),
                    lower: Box::new(lower),
                    upper: Box::new(upper),
                },
                pos,
                depth,
            );
        }
        let op = if self.eat("not") {
            self.expect("in")?;
            NotIn
        } else if self.eat("in") {
            In
        } else {
            let TokenKind::Symbol(symbol) = self.current().kind else {
                return Ok(left);
            };
            let op = match symbol {
                "=" => Eq,
                "!=" => Ne,
                "<" => Lt,
                "<=" => Le,
                ">" => Gt,
                ">=" => Ge,
                "~" => Regex,
                "!~" => NotRegex,
                _ => return Ok(left),
            };
            self.bump();
            op
        };
        let right = self.sum()?;
        self.binary(pos, op, left, right)
    }

    fn sum(&mut self) -> Result<Expr> {
        self.chain(
            Self::product,
            &[("+", BinaryOp::Add), ("-", BinaryOp::Subtract)],
        )
    }

    fn product(&mut self) -> Result<Expr> {
        self.chain(
            Self::signed,
            &[
                ("*", BinaryOp::Multiply),
                ("/", BinaryOp::Divide),
                ("%", BinaryOp::Modulo),
            ],
        )
    }

    fn chain(
        &mut self,
        operand: fn(&mut Self) -> Result<Expr>,
        ops: &[(&str, BinaryOp)],
    ) -> Result<Expr> {
        let pos = self.current().start;
        let mut left = operand(self)?;
        while let Some(&(_, op)) = ops.iter().find(|(token, _)| self.eat(token)) {
            let right = operand(self)?;
            left = self.binary(pos, op, left, right)?;
        }
        Ok(left)
    }

    fn binary(&self, pos: usize, op: BinaryOp, left: Expr, right: Expr) -> Result<Expr> {
        let depth = left.depth.max(right.depth);
        self.make(
            ExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
            pos,
            depth,
        )
    }

    fn signed(&mut self) -> Result<Expr> {
        let pos = self.current().start;
        if self.eat("-") {
            let expr = self.nested(Self::signed)?;
            let depth = expr.depth;
            self.make(
                ExprKind::Unary {
                    op: UnaryOp::Minus,
                    expr: Box::new(expr),
                },
                pos,
                depth,
            )
        } else {
            let postfix = !self.eat("+");
            self.primary(postfix)
        }
    }

    fn primary(&mut self, postfix: bool) -> Result<Expr> {
        let token = self.current();
        let mut expr = if self.eat("(") {
            let first = self.current();
            let mut grouping = self.nested(Self::expr)?;
            if self.eat(",") {
                if grouping.pos != first.start
                    || self.tokens[self.index - 2].end != first.end
                    || !matches!(
                        grouping.kind,
                        ExprKind::Int(_)
                            | ExprKind::BigInt(_)
                            | ExprKind::Decimal(_)
                            | ExprKind::Bool(_)
                            | ExprKind::Date(_)
                            | ExprKind::Null
                            | ExprKind::String(_)
                            | ExprKind::Quoted(_)
                    )
                {
                    return Err(self.error("lists can contain only constants"));
                }
                if let ExprKind::Quoted(text) = grouping.kind {
                    grouping.kind = ExprKind::String(text);
                }
                let mut values = vec![grouping];
                while !self.at(")") {
                    let value = self.literal(false)?;
                    if !matches!(value.kind, ExprKind::Null) {
                        values.push(value);
                    }
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(")")?;
                self.make(ExprKind::List(values), token.start, 1)?
            } else {
                if !postfix {
                    return Err(self.error("expected a constant list"));
                }
                self.expect(")")?;
                return Ok(grouping);
            }
        } else if self.at("select") {
            let select = self.nested(Self::select)?;
            self.make(ExprKind::Subquery(Box::new(select)), token.start, 0)?
        } else if self.eat("%") {
            self.placeholder(token)?
        } else if matches!(token.kind, TokenKind::Word | TokenKind::Quoted)
            && self.at_offset(1, "(")
        {
            self.function()?
        } else if token.kind == TokenKind::Word
            && !self.at("true")
            && !self.at("false")
            && !self.at("null")
        {
            let name = self.identifier()?;
            self.make(ExprKind::Column(name), token.start, 0)?
        } else {
            self.literal(true)?
        };
        if !postfix {
            return Ok(expr);
        }
        loop {
            let depth = expr.depth;
            if self.eat(".") {
                let name = self.identifier()?;
                expr = self.make(
                    ExprKind::Attribute {
                        expr: Box::new(expr),
                        name,
                    },
                    token.start,
                    depth,
                )?;
            } else if self.eat("[") {
                let (key, text) = self.string()?;
                let key = self.make(ExprKind::String(text), key.start, 0)?;
                self.expect("]")?;
                expr = self.make(
                    ExprKind::Subscript {
                        expr: Box::new(expr),
                        key: Box::new(key),
                    },
                    token.start,
                    depth,
                )?;
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn placeholder(&mut self, percent: Token) -> Result<Expr> {
        let name = if self.current().start == percent.end && self.eat("(") {
            let name = self.identifier()?;
            self.expect(")")?;
            name
        } else {
            String::new()
        };
        let adjacent = self.current().start == self.previous_end;
        if !adjacent || !self.eat("s") {
            return Err(Error::new(
                "ParseError",
                percent.start,
                "invalid placeholder",
            ));
        }
        self.make(ExprKind::Placeholder(name), percent.start, 0)
    }

    fn function(&mut self) -> Result<Expr> {
        let pos = self.current().start;
        let name = self.identifier()?;
        self.expect("(")?;
        let args = if self.at(")") {
            Vec::new()
        } else if self.at("*") {
            let token = self.bump();
            vec![self.make(ExprKind::Star, token.start, 0)?]
        } else {
            self.nested(|parser| parser.list(Self::expr))?
        };
        self.expect(")")?;
        let depth = args.iter().map(|arg| arg.depth).max().unwrap_or_default();
        self.make(ExprKind::Call { name, args }, pos, depth)
    }

    fn literal(&mut self, permit_column: bool) -> Result<Expr> {
        let token = self.current();
        let kind = match token.kind {
            TokenKind::Integer => {
                self.check_integer_length(token)?;
                let digits = token.text(&self.source);
                let kind = if let Ok(number) = digits.parse::<i64>() {
                    ExprKind::Int(number)
                } else {
                    ExprKind::BigInt(digits.parse().expect("ASCII integer literal"))
                };
                self.bump();
                kind
            }
            TokenKind::Decimal => {
                let number = token
                    .text(&self.source)
                    .parse()
                    .map_err(|_| self.error("invalid decimal"))?;
                self.bump();
                ExprKind::Decimal(number)
            }
            TokenKind::Date => ExprKind::Date(self.date()?),
            TokenKind::Quoted | TokenKind::String => {
                let (_, value) = self.string()?;
                if permit_column && token.kind == TokenKind::Quoted {
                    ExprKind::Quoted(value)
                } else {
                    ExprKind::String(value)
                }
            }
            _ if self.eat("null") => ExprKind::Null,
            _ if self.eat("true") => ExprKind::Bool(true),
            _ if self.eat("false") => ExprKind::Bool(false),
            _ => return Err(self.error("expected an expression")),
        };
        self.make(kind, token.start, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bql_10_source_text_and_operator_precedence() {
        let Statement::Select(query) = parse(
            "select ( +001 ), - 01, 2 + /* c */ 3 * 4, 8 % 3, not 1 between 0 and 2, 'a' !~ 'b', 1 not in (2, null,), 2000-02-29 from #; ignored",
        )
        .unwrap() else {
            panic!("expected SELECT");
        };
        let names: Vec<_> = query
            .targets
            .iter()
            .map(|target| target.expr.name())
            .collect();
        assert_eq!(
            names,
            [
                "001",
                "- 01",
                "2 + /* c */ 3 * 4",
                "8 % 3",
                "not 1 between 0 and 2",
                "'a' !~ 'b'",
                "1 not in (2, null,)",
                "2000-02-29"
            ]
        );
        let ExprKind::Binary {
            op: BinaryOp::Add,
            right,
            ..
        } = &query.targets[2].expr.kind
        else {
            panic!("expected addition");
        };
        assert!(matches!(
            right.kind,
            ExprKind::Binary {
                op: BinaryOp::Multiply,
                ..
            }
        ));
        let ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } = &query.targets[4].expr.kind
        else {
            panic!("expected NOT");
        };
        assert!(matches!(expr.kind, ExprKind::Between { .. }));
        assert!(matches!(query.from, Some(Source::Table { name, .. }) if name.is_empty()));
    }

    #[test]
    fn bql_10_subqueries_and_ordinals() {
        let query = parse("select n, 1 in (select 1 from #), 2 not in (select 1 from #) from (select number as n) where n > 0 order by (1), 1 desc limit 1").unwrap().select().unwrap();
        assert!(matches!(query.from, Some(Source::Subquery(_))));
        assert!(matches!(query.order_by[0].expr.kind, ExprKind::Int(1)));
        assert!(matches!(query.order_by[1].expr.kind, ExprKind::Index(1)));
        assert!(query.order_by[1].descending);
        let ExprKind::Binary {
            op: BinaryOp::In,
            right,
            ..
        } = &query.targets[1].expr.kind
        else {
            panic!("expected IN");
        };
        assert!(matches!(right.kind, ExprKind::Subquery(_)));
    }

    #[test]
    fn bql_10_postfix_and_special_statements() {
        let query =
            parse("select position.units.number, meta['lineno'], 'a''b' order by 1; ignored")
                .unwrap()
                .select()
                .unwrap();
        let ExprKind::Attribute { name, .. } = &query.targets[0].expr.kind else {
            panic!("expected attribute");
        };
        assert_eq!(name, "number");
        assert_eq!(query.targets[1].expr.name(), "meta['lineno']");
        assert_eq!(query.targets[2].expr.kind, ExprKind::String("a''b".into()));
        let query = parse("balances at units where account ~ 'Assets'")
            .unwrap()
            .select()
            .unwrap();
        assert_eq!(
            query.targets[1].alias.as_deref(),
            Some("SUM(units(position))")
        );
        assert!(query.filter.is_some());
    }

    #[test]
    fn bql_10_errors_point_to_invalid_tokens() {
        for (sql, kind, pos) in [
            ("select *, 1", "ParseError", 8),
            ("select 1 < 2 < 3", "ParseError", 13),
            ("select meta[1]", "ParseError", 12),
            ("select account having count(*) > 0", "ParseError", 15),
            ("select account pivot by 1,2,3", "ParseError", 27),
            ("select 1 order by 1+2", "ParseError", 19),
            ("select 2000-02-30", "ValueError", 7),
        ] {
            let error = parse(sql).unwrap_err();
            assert_eq!((error.kind, error.pos), (kind, pos), "{sql}");
        }
    }

    #[test]
    fn bql_10_keyword_boundaries_and_unary_plus() {
        for sql in [
            "select 1 and_x",
            "select distinct_foo",
            "select true_foo()",
            "select x as true_foo",
            "select 1 where not_a",
            "select +(1, 2)",
        ] {
            assert!(parse(sql).is_ok(), "{sql}");
        }
        for sql in [
            "select true_foo",
            "select 1 from close_bar",
            "select +(1)",
            "select +position.units",
            "select not 2 = abs(number) in null",
        ] {
            assert!(parse(sql).is_err(), "{sql}");
        }
    }
}
