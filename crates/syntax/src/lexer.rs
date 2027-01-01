use std::ops::Range;
use superbean_types::Span;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Space,
    Newline,
    Comment,
    Heading,
    String,
    Number,
    Date(superbean_types::Date),
    Account,
    Currency,
    Key,
    Tag,
    Link,
    Keyword,
    Symbol,
    Invalid,
}
use Kind::*;
#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub kind: Kind,
    pub span: Span,
    pub line: u32,
}
#[derive(Debug)]
pub struct Line {
    pub tokens: Range<usize>,
    pub indented: bool,
}
#[derive(Debug)]
pub struct Tree {
    pub bytes: Vec<u8>,
    pub tokens: Vec<Token>,
    pub lines: Vec<Line>,
    pub statements: Vec<Range<usize>>,
}
impl Tree {
    pub fn reconstruct(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(self.bytes.len());
        for t in &self.tokens {
            b.extend_from_slice(&self.bytes[t.span.start as usize..t.span.end as usize]);
        }
        b
    }
}
fn count(s: &[u8], test: impl Fn(u8) -> bool) -> usize {
    s.iter().take_while(|&&b| test(b)).count()
}
fn number(s: &[u8]) -> (Kind, usize) {
    let mut n = count(s, |b| b.is_ascii_digit());
    if n == 4 && matches!(s.get(n), Some(b'-' | b'/')) {
        let m = count(&s[5..], |b| b.is_ascii_digit());
        if m > 0 && matches!(s.get(5 + m), Some(b'-' | b'/')) {
            let d = count(&s[m + 6..], |b| b.is_ascii_digit());
            if d > 0 {
                let len = m + 6 + d;
                return (date(&s[..len]).map(Date).unwrap_or(Invalid), len);
            }
        }
    }
    let mut kind =
        if n > 3 && s.get(n) == Some(&b',') && s.get(n + 1).is_some_and(u8::is_ascii_digit) {
            Invalid
        } else {
            Number
        };
    while s.get(n) == Some(&b',') && s.get(n + 1).is_some_and(u8::is_ascii_digit) {
        let k = count(&s[n + 1..], |b| b.is_ascii_digit());
        if k != 3 {
            kind = Invalid
        }
        n += k + 1;
    }
    if s.get(n) == Some(&b'.') {
        n += 1 + count(&s[n + 1..], |b| b.is_ascii_digit())
    }
    (kind, n)
}
fn date(raw: &[u8]) -> Result<superbean_types::Date, &'static str> {
    let text = std::str::from_utf8(raw).map_err(|_| "")?;
    let (year, rest) = text.split_once(['-', '/']).ok_or("")?;
    let (month, day) = rest.split_once(['-', '/']).ok_or("")?;
    if year.len() != 4
        || [year, month, day]
            .into_iter()
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("");
    }
    let year: u16 = year.parse().map_err(|_| "year is out of range")?;
    if year == 0 {
        return Err("year 0 is out of range");
    }
    let month: u8 = month.parse().map_err(|_| "month must be in 1..12")?;
    if !(1..=12).contains(&month) {
        return Err("month must be in 1..12");
    }
    let day: u8 = day.parse().map_err(|_| "day is out of range for month")?;
    superbean_types::Date::new(year, month, day).map_err(|_| "day is out of range for month")
}

/// Explain an invalid token using the original bytes.
pub fn invalid_token(raw: &[u8]) -> std::string::String {
    if let Err(reason) = date(raw)
        && !reason.is_empty()
    {
        return format!("ValueError: {reason}");
    }
    if let Some(inner) = raw.strip_prefix(b"\"").and_then(|s| s.strip_suffix(b"\""))
        && let Err(error) = std::str::from_utf8(inner)
    {
        let offset = error.valid_up_to();
        let byte = inner[offset];
        let reason = if !(0xc2..=0xf4).contains(&byte) {
            "invalid start byte"
        } else if error.error_len().is_none() {
            "unexpected end of data"
        } else {
            "invalid continuation byte"
        };
        return format!(
            "UnicodeDecodeError: 'utf-8' codec can't decode byte 0x{byte:02x} in position {offset}: {reason}"
        );
    }
    match std::str::from_utf8(raw) {
        Ok(text) => format!("Invalid token: '{text}'"),
        Err(_) => {
            let text = raw
                .iter()
                .map(|b| {
                    if b.is_ascii_graphic() {
                        char::from(*b).to_string()
                    } else {
                        format!("\\x{b:02x}")
                    }
                })
                .collect::<std::string::String>();
            format!("Invalid token: '{text}'")
        }
    }
}

/// Baseline name for a punctuation token.
pub fn symbol_name(text: &str) -> &'static str {
    match text {
        "{" => "LCURL",
        "}" => "RCURL",
        "{{" => "LCURLCURL",
        "}}" => "RCURLCURL",
        "@" => "AT",
        "@@" => "ATAT",
        "," => "COMMA",
        "~" => "TILDE",
        "+" => "PLUS",
        "-" => "MINUS",
        "*" => "ASTERISK",
        "/" => "SLASH",
        "(" => "LPAREN",
        ")" => "RPAREN",
        "#" => "HASH",
        "!" | "&" | "?" | "%" => "FLAG",
        "|" => "PIPE",
        ":" => "COLON",
        _ => "error",
    }
}

fn word(s: &[u8], continuation: bool) -> (Kind, usize) {
    let first = s[0];
    let letter = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b >= 128;
    if first.is_ascii_lowercase() {
        // A previous keyword already checked the entire run for a trailing colon.
        let n = if continuation {
            0
        } else {
            count(s, |b| letter(b) || b == b'_')
        };
        if n >= 2 && s.get(n) == Some(&b':') {
            return (Key, n + 1);
        }
        const KEYWORDS: &[&[u8]] = &[
            b"txn",
            b"open",
            b"close",
            b"commodity",
            b"price",
            b"balance",
            b"pad",
            b"note",
            b"event",
            b"document",
            b"query",
            b"custom",
            b"option",
            b"plugin",
            b"include",
            b"pushtag",
            b"poptag",
            b"pushmeta",
            b"popmeta",
        ];
        for word in KEYWORDS {
            if s.starts_with(word) {
                return (Keyword, word.len());
            }
        }
        return (Invalid, n.max(1));
    }
    let mut n = count(s, letter);
    let root = n;
    while s.get(n) == Some(&b':')
        && s.get(n + 1)
            .is_some_and(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b >= 128)
    {
        n += 1 + count(&s[n + 1..], letter);
    }
    if n > root {
        return (Account, n);
    }
    if first >= 128 {
        return (Invalid, n.max(1));
    }
    let mut k = 1 + count(&s[1..], |b| {
        b.is_ascii_uppercase() || b.is_ascii_digit() || b"._-'".contains(&b)
    });
    while k > 1 && !s[k - 1].is_ascii_alphanumeric() {
        k -= 1
    }
    if k == 1 && !matches!(s.get(1), Some(b' ' | b'\t' | b'\n')) {
        return (Invalid, n.max(1));
    }
    (
        match &s[..k] {
            b"TRUE" | b"FALSE" | b"NULL" => Keyword,
            _ => Currency,
        },
        k,
    )
}
fn scan(s: &[u8], bol: bool, continuation: bool) -> (Kind, usize) {
    match s[0] {
        b'\n' => (Newline, 1),
        b'\r' if s.get(1) == Some(&b'\n') => (Newline, 2),
        b' ' | b'\t' => (Space, count(s, |b| matches!(b, b' ' | b'\t'))),
        b';' => (Comment, count(s, |b| !matches!(b, b'\r' | b'\n'))),
        b':' if bol => (Heading, count(s, |b| !matches!(b, b'\r' | b'\n'))),
        b'*' | b'!' | b'&' | b'?' | b'%' | b'#'
            if bol
                && s.get(1).is_some_and(|b| {
                    *b != b'\n' && (s[0] != b'#' || !b.is_ascii_alphanumeric())
                }) =>
        {
            (Heading, count(s, |b| !matches!(b, b'\r' | b'\n')))
        }
        b'"' => {
            let mut n = 1;
            while n < s.len() {
                match s[n] {
                    b'"' => return (String, n + 1),
                    b'\\' => n += 2,
                    _ => n += 1,
                }
            }
            (Invalid, count(s, |b| b != b'\n'))
        }
        b'0'..=b'9' => number(s),
        b'#' | b'^' => {
            let n = count(&s[1..], |b| {
                b.is_ascii_alphanumeric() || b"_-./".contains(&b)
            });
            (
                if n == 0 {
                    if s[0] == b'#' { Symbol } else { Invalid }
                } else if s[0] == b'#' {
                    Tag
                } else {
                    Link
                },
                1 + n,
            )
        }
        b'/' => {
            let (kind, len) = word(s, continuation);
            if kind == Currency && s[..len].iter().any(u8::is_ascii_uppercase) {
                (kind, len)
            } else {
                (Symbol, 1)
            }
        }
        b'a'..=b'z' | b'A'..=b'Z' | 128..=255 => word(s, continuation),
        b'{' | b'}' | b'@' if s.get(1) == Some(&s[0]) => (Symbol, 2),
        b if b"{}@,~+-*/()!&?%|:".contains(&b) => (Symbol, 1),
        _ => (Invalid, 1),
    }
}
/// Scan a lossless token tree without parsing directives.
pub fn lex(bytes: &[u8]) -> Tree {
    let mut tree = Tree {
        bytes: bytes.to_vec(),
        tokens: vec![],
        lines: vec![],
        statements: vec![],
    };
    let (mut pos, mut line, mut start) = (0, 1u32, 0);
    while pos < bytes.len() {
        let (mut kind, len) = scan(
            &bytes[pos..],
            start == tree.tokens.len(),
            tree.tokens.last().is_some_and(|t| t.kind == Keyword),
        );
        let len = if kind == Invalid && date(&bytes[pos..pos + len]) == Err("") {
            len.max(count(&bytes[pos..], |b| !b.is_ascii_whitespace()))
        } else {
            len
        };
        let part = &bytes[pos..pos + len];
        if !matches!(kind, Heading | Comment) && std::str::from_utf8(part).is_err() {
            kind = Invalid
        }
        tree.tokens.push(Token {
            kind,
            span: Span {
                start: pos as u64,
                end: (pos + len) as u64,
            },
            line,
        });
        line = line.saturating_add(part.iter().filter(|&&b| b == b'\n').count() as u32);
        pos += len;
        if kind == Newline || pos == bytes.len() {
            let indented = tree.tokens[start].kind == Space;
            let i = tree.lines.len();
            let restarts = indented
                && tree
                    .tokens
                    .get(start + 1)
                    .is_some_and(|t| matches!(t.kind, Date(_)));
            if indented
                && !restarts
                && let Some(r) = tree.statements.last_mut()
            {
                r.end = i + 1
            } else {
                tree.statements.push(i..i + 1)
            }
            tree.lines.push(Line {
                tokens: start..tree.tokens.len(),
                indented,
            });
            start = tree.tokens.len();
        }
    }
    tree
}
