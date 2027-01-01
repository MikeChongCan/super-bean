use crate::{Error, Result, bad, class::Class, limit};
use std::{collections::BTreeMap, iter::Peekable, str::Chars};

#[derive(Clone, Copy, Default)]
struct Flags {
    ascii: bool,
    ignore: bool,
    verbose: bool,
    multi: bool,
    dotall: bool,
}

#[derive(Debug, Copy, Clone)]
pub enum Group {
    Plain,
    Capture(usize),
    Atomic,
    Look {
        positive: bool,
        behind: Option<usize>,
    },
    Conditional(usize),
}
#[derive(Debug)]
pub enum Atom {
    Set(Class),
    Begin(bool),
    End(bool),
    AbsoluteEnd,
    Boundary {
        positive: bool,
        ascii: bool,
    },
    Reference {
        id: usize,
        ignore: bool,
        ascii: bool,
    },
    Nested(Group, Branches),
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Mode {
    Greedy,
    Lazy,
    Possessive,
}

#[derive(Debug, Copy, Clone)]
pub struct Repeat {
    pub min: usize,
    pub max: usize,
    pub mode: Mode,
}

#[derive(Debug)]
pub struct Node {
    pub atom: Atom,
    pub repeat: Option<Repeat>,
    width: Option<usize>,
}

pub type Branches = Vec<Vec<Node>>;

struct Frame {
    flags: Flags,
    kind: Group,
    branches: Branches,
    first_forbidden: usize,
}

impl Frame {
    fn new(flags: Flags, kind: Group, first_forbidden: usize) -> Self {
        Self {
            flags,
            kind,
            branches: vec![vec![]],
            first_forbidden,
        }
    }
    fn width(&self) -> Option<usize> {
        let mut width = None;
        for branch in &self.branches {
            let mut sum = 0usize;
            for n in branch {
                if n.repeat.is_some_and(|q| q.max == 0) {
                    continue;
                }
                let mut count = n.width?;
                if let Some(q) = n.repeat {
                    if q.min != q.max && count != 0 {
                        return None;
                    }
                    count = count.checked_mul(q.min)?;
                }
                sum = sum.checked_add(count)?;
            }
            if width.is_some_and(|w| w != sum) {
                return None;
            }
            width = Some(sum);
        }
        if matches!(self.kind, Group::Conditional(_))
            && self.branches.len() == 1
            && width != Some(0)
        {
            return None;
        }
        width
    }
}

impl Node {
    fn nullable(&self) -> bool {
        if self.repeat.is_some_and(|q| q.min == 0) {
            return true;
        }
        if let Some(width) = self.width {
            return width == 0;
        }
        match &self.atom {
            Atom::Nested(_, choices) => choices.iter().any(|seq| seq.iter().all(Node::nullable)),
            _ => true,
        }
    }
}

#[derive(Default)]
pub struct Exceptions {
    pub final_newline: bool,
    pub non_ascii: bool,
    pub empty: bool,
}

pub struct Parsed {
    pub branches: Branches,
    pub names: BTreeMap<String, usize>,
    pub count: usize,
    pub legacy: bool,
    pub linear: bool,
    pub exceptions: Exceptions,
}

struct Parser<'a> {
    chars: Peekable<Chars<'a>>,
    names: BTreeMap<String, usize>,
    widths: Vec<Option<Option<usize>>>,
    legacy: bool,
    linear: bool,
    exceptions: Exceptions,
    global_mode: Option<char>,
    max_condition: usize,
    cost: usize,
}

pub fn identifier(s: &str) -> bool {
    let mut it = s.chars();
    it.next()
        .is_some_and(|c| c == '_' || unicode_ident::is_xid_start(c))
        && it.all(unicode_ident::is_xid_continue)
}

pub fn parse(pattern: &str, ignore: bool, legacy: bool) -> Result<Parsed> {
    if pattern.len() > 64 * 1024 {
        return Err(limit("pattern bytes"));
    }
    let mut parser = Parser {
        chars: pattern.chars().peekable(),
        names: BTreeMap::new(),
        widths: vec![None],
        legacy,
        linear: true,
        exceptions: Default::default(),
        global_mode: None,
        max_condition: 0,
        cost: 0,
    };
    let branches = parser.expression(Flags {
        ignore,
        ..Default::default()
    })?;
    if parser.max_condition >= parser.widths.len() {
        return Err(bad("invalid group reference"));
    }
    Ok(Parsed {
        branches,
        names: parser.names,
        count: parser.widths.len(),
        legacy,
        linear: parser.linear,
        exceptions: parser.exceptions,
    })
}

impl Parser<'_> {
    fn take(&mut self, c: char) -> bool {
        self.chars.next_if_eq(&c).is_some()
    }
    fn next(&mut self) -> Result<char> {
        self.chars
            .next()
            .ok_or_else(|| bad("unexpected end of pattern"))
    }
    fn until(&mut self, end: char) -> Result<String> {
        let mut name = String::new();
        loop {
            let c = self.next()?;
            if c == end {
                return Ok(name);
            }
            name.push(c);
        }
    }
    fn spend(&mut self, n: usize) -> Result<()> {
        self.cost += n;
        if self.cost > 128 * 1024 {
            return Err(limit("compiled class size"));
        }
        Ok(())
    }
    fn expression(&mut self, flags: Flags) -> Result<Branches> {
        let mut frame = Frame::new(flags, Group::Plain, usize::MAX);
        let mut stack = Vec::new();
        while let Some(c) = self.chars.next() {
            let flags = frame.flags;
            if flags.verbose {
                if " \t\n\r\x0b\x0c".contains(c) {
                    continue;
                }
                if c == '#' {
                    while let Some(c) = self.chars.next() {
                        if c == '\n' {
                            break;
                        }
                        if c == '\\' {
                            self.chars.next();
                        }
                    }
                    continue;
                }
            }
            if let Some(q) = self.quantifier(c)? {
                let node = frame
                    .branches
                    .last_mut()
                    .unwrap()
                    .last_mut()
                    .ok_or_else(|| bad("nothing to repeat"))?;
                if matches!(
                    node.atom,
                    Atom::Begin(_) | Atom::End(_) | Atom::AbsoluteEnd | Atom::Boundary { .. }
                ) {
                    return Err(bad("nothing to repeat"));
                }
                if node.repeat.is_some() {
                    return Err(bad("multiple repeat"));
                }
                // The DFA discards a final empty iteration of a nullable capture.
                if q.mode == Mode::Possessive || (q.max > 1 && node.nullable()) {
                    self.linear = false;
                }
                node.repeat = Some(q);
                continue;
            }
            let (atom, width) = match c {
                '|' => {
                    if matches!(frame.kind, Group::Conditional(_)) && frame.branches.len() == 2 {
                        return Err(bad("conditional has more than two branches"));
                    }
                    frame.branches.push(vec![]);
                    continue;
                }
                '(' => {
                    if self.take('?') {
                        if self.take('#') {
                            loop {
                                match self.next()? {
                                    ')' => break,
                                    '\\' => {
                                        self.next()?;
                                    }
                                    _ => {}
                                }
                            }
                            continue;
                        }
                        if self.chars.clone().take(2).eq(['P', '=']) {
                            self.chars.nth(1);
                            let name = self.until(')')?;
                            let id = *self
                                .names
                                .get(&name)
                                .ok_or_else(|| bad("unknown group name"))?;
                            self.reference(id, flags, frame.first_forbidden)?
                        } else {
                            let initial = stack.is_empty()
                                && frame.branches.len() == 1
                                && frame.branches[0].is_empty();
                            let Some((kind, new_flags)) = self.extension(&mut frame, initial)?
                            else {
                                continue;
                            };
                            if stack.len() >= 128 {
                                return Err(limit("group nesting"));
                            }
                            let mut forbid = frame.first_forbidden;
                            if matches!(
                                kind,
                                Group::Look {
                                    behind: Some(_),
                                    ..
                                }
                            ) {
                                forbid = forbid.min(self.widths.len());
                            }
                            stack.push(frame);
                            frame = Frame::new(new_flags, kind, forbid);
                            continue;
                        }
                    } else {
                        if stack.len() >= 128 {
                            return Err(limit("group nesting"));
                        }
                        let forbid = frame.first_forbidden;
                        stack.push(frame);
                        frame = Frame::new(flags, self.capture(None)?, forbid);
                        continue;
                    }
                }
                ')' => {
                    let mut width = frame.width();
                    match &mut frame.kind {
                        Group::Capture(id) => self.widths[*id] = Some(width),
                        Group::Look { behind, .. } => {
                            if behind.is_some() {
                                *behind = Some(width.ok_or_else(|| {
                                    bad("look-behind requires fixed-width pattern")
                                })?);
                            }
                            width = Some(0);
                        }
                        _ => {}
                    }
                    let atom = Atom::Nested(frame.kind, frame.branches);
                    frame = stack.pop().ok_or_else(|| bad("unbalanced parenthesis"))?;
                    (atom, width)
                }
                '[' => (Atom::Set(self.class(flags)?), Some(1)),
                '.' => (
                    Atom::Set(if flags.dotall {
                        Class::default().invert()
                    } else {
                        Class::single(10).invert()
                    }),
                    Some(1),
                ),
                '^' => (Atom::Begin(flags.multi), Some(0)),
                '$' => {
                    self.exceptions.final_newline |= !flags.multi;
                    (Atom::End(flags.multi), Some(0))
                }
                '\\' => match self.next()? {
                    'A' => (Atom::Begin(false), Some(0)),
                    'Z' => (Atom::AbsoluteEnd, Some(0)),
                    'z' if !self.legacy => (Atom::AbsoluteEnd, Some(0)),
                    c @ ('b' | 'B') => {
                        self.exceptions.non_ascii |= !flags.ascii;
                        self.exceptions.empty |= self.legacy && c == 'B';
                        (
                            Atom::Boundary {
                                positive: c == 'b',
                                ascii: flags.ascii,
                            },
                            Some(0),
                        )
                    }
                    c @ '1'..='9' if !self.octal(c) => {
                        let mut id = c.to_digit(10).unwrap() as usize;
                        if let Some(d) = self.chars.next_if(char::is_ascii_digit) {
                            id = id * 10 + d.to_digit(10).unwrap() as usize;
                        }
                        self.reference(id, flags, frame.first_forbidden)?
                    }
                    e => (
                        Atom::Set(
                            self.escape(e, flags)?
                                .finish(flags.ignore, flags.ascii, false),
                        ),
                        Some(1),
                    ),
                },
                _ => (
                    Atom::Set(Class::single(c as u32).finish(flags.ignore, flags.ascii, false)),
                    Some(1),
                ),
            };
            if let Atom::Set(cls) = &atom {
                self.spend(cls.size())?;
            }
            frame.branches.last_mut().unwrap().push(Node {
                atom,
                width,
                repeat: None,
            });
        }
        if !stack.is_empty() {
            return Err(bad("unterminated group"));
        }
        Ok(frame.branches)
    }
    fn capture(&mut self, name: Option<String>) -> Result<Group> {
        let id = self.widths.len();
        if id > 1024 {
            return Err(limit("capture count"));
        }
        if let Some(name) = name
            && (!identifier(&name) || self.names.insert(name, id).is_some())
        {
            return Err(bad("invalid or repeated group name"));
        }
        self.widths.push(None);
        Ok(Group::Capture(id))
    }
    fn reference(
        &mut self,
        id: usize,
        flags: Flags,
        forbid: usize,
    ) -> Result<(Atom, Option<usize>)> {
        if id >= forbid {
            return Err(bad("cannot refer to group defined in same lookbehind"));
        }
        let width = self
            .widths
            .get(id)
            .copied()
            .flatten()
            .ok_or_else(|| bad("invalid or open group reference"))?;
        self.linear = false;
        Ok((
            Atom::Reference {
                id,
                ignore: flags.ignore,
                ascii: flags.ascii,
            },
            width,
        ))
    }
    fn extension(&mut self, frame: &mut Frame, initial: bool) -> Result<Option<(Group, Flags)>> {
        let mut flags = frame.flags;
        let kind = match self.next()? {
            ':' => Group::Plain,
            '<' => {
                let op = self.next()?;
                if !matches!(op, '=' | '!') {
                    return Err(bad("invalid lookbehind"));
                }
                self.linear = false;
                Group::Look {
                    positive: op == '=',
                    behind: Some(0),
                }
            }
            'P' if self.take('<') => {
                let name = self.until('>')?;
                self.capture(Some(name))?
            }
            '>' => {
                self.linear = false;
                Group::Atomic
            }
            c @ ('=' | '!') => {
                self.linear = false;
                Group::Look {
                    positive: c == '=',
                    behind: None,
                }
            }
            '(' => {
                let name = self.until(')')?;
                let id = if !name.is_empty() && name.bytes().all(|c| c.is_ascii_digit()) {
                    name.parse::<usize>()
                        .map_err(|_| bad("invalid conditional group"))?
                } else {
                    *self
                        .names
                        .get(&name)
                        .ok_or_else(|| bad("unknown group name"))?
                };
                if id == 0 || id >= frame.first_forbidden {
                    return Err(bad("invalid conditional group"));
                }
                self.max_condition = self.max_condition.max(id);
                self.linear = false;
                Group::Conditional(id)
            }
            c => {
                let mut enabled = String::new();
                let mut disabled = String::new();
                let mut off = false;
                let mut next = c;
                while "aimsux-".contains(next) {
                    match next {
                        '-' if !off => off = true,
                        '-' => return Err(bad("invalid flag")),
                        'a' | 'u' if off => return Err(bad("cannot disable ASCII or Unicode")),
                        _ if off => disabled.push(next),
                        _ => enabled.push(next),
                    }
                    next = self.next()?;
                }
                if enabled.is_empty() && !off
                    || !matches!(next, ':' | ')')
                    || (off && disabled.is_empty())
                    || disabled.chars().any(|x| enabled.contains(x))
                    || (enabled.contains('a') && enabled.contains('u'))
                {
                    return Err(bad("invalid flags"));
                }
                if next == ')' && (!initial || off) {
                    return Err(bad("invalid global flags"));
                }
                for (chars, set) in [(enabled, true), (disabled, false)] {
                    for fl in chars.chars() {
                        match fl {
                            'a' | 'u' => {
                                if next == ')'
                                    && self.global_mode.replace(fl).is_some_and(|m| m != fl)
                                {
                                    return Err(Error {
                                        kind: "ValueError",
                                        message: "ASCII and UNICODE flags are incompatible",
                                    });
                                }
                                flags.ascii = fl == 'a';
                            }
                            'm' => flags.multi = set,
                            'i' => flags.ignore = set,
                            's' => flags.dotall = set,
                            'x' => flags.verbose = set,
                            _ => unreachable!(),
                        }
                    }
                }
                if next == ')' {
                    frame.flags = flags;
                    return Ok(None);
                }
                Group::Plain
            }
        };
        Ok(Some((kind, flags)))
    }
    fn quantifier(&mut self, c: char) -> Result<Option<Repeat>> {
        let (min, max) = match c {
            '?' => (0, 1),
            '*' => (0, usize::MAX),
            '+' => (1, usize::MAX),
            '{' => {
                let saved = self.chars.clone();
                let digits = |it: &mut Peekable<Chars>| {
                    std::iter::from_fn(|| it.next_if(char::is_ascii_digit)).collect::<String>()
                };
                let lo = digits(&mut self.chars);
                let hi = if self.take(',') {
                    Some(digits(&mut self.chars))
                } else {
                    None
                };
                if !self.take('}') || (lo.is_empty() && hi.is_none()) {
                    self.chars = saved;
                    return Ok(None);
                }
                let number = |s: &str| {
                    s.parse::<u32>()
                        .ok()
                        .filter(|n| *n < u32::MAX)
                        .map(|n| n as usize)
                        .ok_or(Error {
                            kind: "OverflowError",
                            message: "the repetition number is too large",
                        })
                };
                let min = if lo.is_empty() { 0 } else { number(&lo)? };
                let max = match hi {
                    None => min,
                    Some(s) if s.is_empty() => usize::MAX,
                    Some(s) => number(&s)?,
                };
                if min > max {
                    return Err(bad("min repeat greater than max repeat"));
                }
                (min, max)
            }
            _ => return Ok(None),
        };
        let mode = if self.take('?') {
            Mode::Lazy
        } else if self.take('+') {
            Mode::Possessive
        } else {
            Mode::Greedy
        };
        Ok(Some(Repeat { min, max, mode }))
    }
    fn octal(&self, c: char) -> bool {
        let mut it = self.chars.clone();
        c == '0'
            || (c.is_digit(8)
                && it.next().is_some_and(|x| x.is_digit(8))
                && it.next().is_some_and(|x| x.is_digit(8)))
    }
    fn escape(&mut self, c: char, flags: Flags) -> Result<Class> {
        let code = match c {
            's' | 'S' | 'd' | 'D' | 'w' | 'W' => return Ok(Class::shorthand(c, flags.ascii)),
            'x' | 'u' | 'U' => {
                let n = match c {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let mut code = 0;
                for _ in 0..n {
                    code = code * 16
                        + self
                            .next()?
                            .to_digit(16)
                            .ok_or_else(|| bad("incomplete escape"))?;
                }
                if code > 0x10ffff {
                    return Err(bad("invalid Unicode code point"));
                }
                code
            }
            'N' => {
                if !self.take('{') {
                    return Err(bad("missing { in Unicode escape"));
                }
                let name = self.until('}')?;
                unicode_escape(&name).ok_or_else(|| bad("unknown Unicode name"))?
            }
            '0'..='7' => {
                let mut n = c.to_digit(8).unwrap();
                for _ in 0..2 {
                    if let Some(d) = self.chars.next_if(|d| d.is_digit(8)) {
                        n = n * 8 + d.to_digit(8).unwrap();
                    } else {
                        break;
                    }
                }
                if n > 255 {
                    return Err(bad("octal escape outside range"));
                }
                n
            }
            'a' => 7,
            'b' => 8,
            't' => 9,
            'n' => 10,
            'v' => 11,
            'f' => 12,
            'r' => 13,
            _ if c.is_ascii_alphanumeric() => return Err(bad("bad escape")),
            _ => c as u32,
        };
        Ok(Class::single(code))
    }
    fn item(&mut self, flags: Flags) -> Result<Class> {
        let c = self.next()?;
        if c == '\\' {
            let e = self.next()?;
            self.escape(e, flags)
        } else {
            Ok(Class::single(c as u32))
        }
    }
    fn class(&mut self, flags: Flags) -> Result<Class> {
        let negative = self.take('^');
        let mut cls = Class::default();
        loop {
            let first = self.item(flags)?;
            if self.take('-') {
                if self.take(']') {
                    cls.add(first);
                    cls.add(Class::single(45));
                    break;
                }
                cls.range(first, self.item(flags)?)?;
            } else {
                self.spend(first.size())?;
                cls.add(first);
            }
            if self.take(']') {
                break;
            }
        }
        Ok(cls.finish(flags.ignore, flags.ascii, negative))
    }
}

fn unicode_escape(name: &str) -> Option<u32> {
    // unicode_names2 4.0.0 reads the byte before a leading hyphen.
    if !name.as_bytes().first()?.is_ascii_alphabetic() || !name.is_ascii() {
        return None;
    }
    let upper = name.to_ascii_uppercase();
    let aliases = crate::tables::ALIASES;
    if let Ok(i) = aliases.binary_search_by_key(&upper.as_str(), |&(alias, _)| alias) {
        return Some(aliases[i].1);
    }
    // unicode_names2 has no names for these ideographs.
    if let Some(hex) = upper.strip_prefix("TANGUT IDEOGRAPH-") {
        let code = u32::from_str_radix(hex, 16).ok()?;
        let known = crate::tables::TANGUT
            .iter()
            .any(|&(first, last)| (first..=last).contains(&code));
        return (known && format!("{code:X}") == hex).then_some(code);
    }
    let ch = unicode_names2::character(&upper)?;
    (unicode_names2::name(ch)?.to_string() == upper).then_some(ch as u32)
}
