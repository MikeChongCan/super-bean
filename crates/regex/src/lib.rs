//! String regular expressions shared by query functions and native plugins.
mod backtrack;
mod class;
mod linear;
mod parse;
mod replacement;
mod tables;

use replacement::{Replacement, replacement};
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct Error {
    pub kind: &'static str,
    pub message: &'static str,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind, self.message)
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
fn bad(message: &'static str) -> Error {
    Error {
        kind: "PatternError",
        message,
    }
}
fn limit(reason: &'static str) -> Error {
    Error {
        kind: "RegexLimitError",
        message: reason,
    }
}
const STEPS: usize = 2_000_000;

#[derive(Clone)]
pub struct Regex(Arc<Program>);

struct Program {
    parsed: parse::Parsed,
    linear: Option<regex::Regex>,
}

#[derive(Debug)]
pub struct Captures<'a> {
    text: &'a str,
    groups: Vec<Option<(usize, usize)>>,
}

impl<'a> Captures<'a> {
    pub fn get(&self, i: usize) -> Option<&'a str> {
        self.groups.get(i)?.map(|(a, b)| &self.text[a..b])
    }
    pub fn groups(&self) -> impl Iterator<Item = Option<&'a str>> + '_ {
        (0..self.groups.len()).map(|i| self.get(i))
    }
    pub fn span(&self) -> (usize, usize) {
        self.groups[0].unwrap()
    }
}

impl Regex {
    pub fn new(pattern: &str, ignore: bool) -> Result<Self> {
        Self::compile(pattern, ignore, false)
    }

    /// The pinned beanquery baseline runs under Python 3.13.
    pub fn bql(pattern: &str, ignore: bool) -> Result<Self> {
        Self::compile(pattern, ignore, true)
    }

    fn compile(pattern: &str, ignore: bool, legacy: bool) -> Result<Self> {
        let parsed = parse::parse(pattern, ignore, legacy)?;
        let linear = if parsed.linear {
            Some(linear::compile(&parsed.branches)?)
        } else {
            None
        };
        Ok(Self(Arc::new(Program { parsed, linear })))
    }
    pub fn names(&self) -> &std::collections::BTreeMap<String, usize> {
        &self.0.parsed.names
    }
    // Plain $ and word boundaries can use the automaton whenever
    // Python and Rust agree on those assertions for the whole subject.
    fn linear(&self, text: &str) -> Option<&regex::Regex> {
        let e = &self.0.parsed.exceptions;
        self.0.linear.as_ref().filter(|_| {
            !(e.final_newline && text.ends_with('\n')
                || e.non_ascii && !text.is_ascii()
                || e.empty && text.is_empty())
        })
    }
    pub fn is_match(&self, text: &str) -> Result<bool> {
        if let Some(re) = self.linear(text) {
            return Ok(re.is_match(text));
        }
        Ok(self.search(text)?.is_some())
    }
    pub fn prefix(&self, text: &str) -> Result<bool> {
        if let Some(re) = self.linear(text) {
            return Ok(re.find(text).is_some_and(|m| m.start() == 0));
        }
        let mut budget = STEPS;
        Ok(backtrack::run(&self.0.parsed, text, 0, false, true, &mut budget)?.is_some())
    }
    fn at<'a>(
        &self,
        text: &'a str,
        start: usize,
        budget: &mut usize,
    ) -> Result<Option<Captures<'a>>> {
        if let Some(re) = self.linear(text) {
            return Ok(re.captures_at(text, start).map(|caps| Captures {
                text,
                // The linear engine omits trailing groups under a zero repetition.
                groups: (0..self.0.parsed.count)
                    .map(|i| caps.get(i).map(|m| (m.start(), m.end())))
                    .collect(),
            }));
        }
        backtrack::run(&self.0.parsed, text, start, false, false, budget)
    }
    pub fn search<'a>(&self, text: &'a str) -> Result<Option<Captures<'a>>> {
        let mut budget = STEPS;
        self.at(text, 0, &mut budget)
    }
    pub fn for_each<'a>(&self, text: &'a str, mut accept: impl FnMut(&Captures<'a>)) -> Result<()> {
        let mut budget = STEPS;
        let mut pos = 0;
        while let Some(m) = self.at(text, pos, &mut budget)? {
            accept(&m);
            let (a, b) = m.span();
            pos = b;
            if a == b {
                if pos == text.len() {
                    break;
                }
                // Python also tries a non-empty alternative at the same position.
                if let Some(second) =
                    backtrack::run(&self.0.parsed, text, pos, true, true, &mut budget)?
                {
                    accept(&second);
                    pos = second.span().1;
                } else {
                    pos += text[pos..].chars().next().unwrap().len_utf8();
                }
            }
        }
        Ok(())
    }
    pub fn sub(&self, template: &str, text: &str) -> Result<String> {
        let parts = replacement(self, template)?;
        let mut result = String::new();
        let mut last = 0;
        self.for_each(text, |m| {
            let (a, b) = m.span();
            result.push_str(&text[last..a]);
            for part in &parts {
                match part {
                    Replacement::Text(t) => result.push_str(t),
                    Replacement::Group(i) => result.push_str(m.get(*i).unwrap_or_default()),
                }
            }
            last = b;
        })?;
        result.push_str(&text[last..]);
        Ok(result)
    }
}

/// Python's Unicode word class.
pub fn is_word(c: char) -> bool {
    class::word(c, false)
}

/// Python's Unicode decimal digit class.
pub fn is_digit(c: char) -> bool {
    class::contains(tables::DIGIT, c as u32)
}
