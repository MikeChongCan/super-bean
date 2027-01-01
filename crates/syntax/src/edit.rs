use super::{Kind as K, ParseResult, Tree, lex};
use crate::format::{DirectiveEdit, EditError, directive_range, edit, edit_text, line_ending};
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum LineKey<'a> {
    Header,
    Meta(Option<usize>, &'a str),
    Posting(usize),
    Annotations,
}

struct SourceLine<'a> {
    key: LineKey<'a>,
    fields: BTreeMap<usize, Range<usize>>,
    annotations: Vec<(&'a str, Range<usize>)>,
    range: Range<usize>,
    content: Range<usize>,
    has_comment: bool,
}

fn transaction_flag(flag: &str) -> bool {
    flag.len() == 1 && (flag.as_bytes()[0].is_ascii_uppercase() || "*!&#?%".contains(flag))
}

#[derive(Clone)]
struct Token<'a> {
    kind: K,
    text: &'a str,
    range: Range<usize>,
}
impl Token<'_> {
    fn starts_number(&self) -> bool {
        self.kind == K::Number || matches!(self.text, "(" | "+" | "-")
    }
}

struct Fields<'a, 'b> {
    tokens: &'b [Token<'a>],
    next: usize,
    fields: BTreeMap<usize, Range<usize>>,
}
impl<'a> Fields<'a, '_> {
    fn peek(&self) -> Option<&Token<'a>> {
        self.tokens.get(self.next)
    }
    fn at(&self, text: &str) -> bool {
        self.peek().is_some_and(|t| t.text == text)
    }
    fn at_kind(&self, kind: K) -> bool {
        self.peek().is_some_and(|t| t.kind == kind)
    }
    fn capture(&mut self, id: usize, read: impl FnOnce(&mut Self)) {
        let start = self.next;
        read(self);
        if start < self.next {
            self.fields.insert(
                id,
                self.tokens[start].range.start..self.tokens[self.next - 1].range.end,
            );
        }
    }
    fn one(&mut self, id: usize) {
        self.capture(id, |f| f.advance());
    }
    fn advance(&mut self) {
        self.next += usize::from(self.peek().is_some());
    }
    fn until(&mut self, close: &str) {
        while self.peek().is_some() && !self.at(close) {
            self.advance();
        }
        self.advance();
    }
    fn number(&mut self) {
        if !self.peek().is_some_and(Token::starts_number) {
            return;
        }
        loop {
            while self.at("+") || self.at("-") {
                self.advance();
            }
            if self.at("(") {
                let mut depth = 0;
                while let Some(token) = self.peek() {
                    match token.text {
                        "(" => depth += 1,
                        ")" => depth -= 1,
                        _ => {}
                    }
                    self.advance();
                    if depth == 0 {
                        break;
                    }
                }
            } else {
                self.advance();
            }
            if !self
                .peek()
                .is_some_and(|t| matches!(t.text, "+" | "-" | "*" | "/"))
            {
                break;
            }
            self.advance();
        }
    }
    fn value(&mut self) {
        if self.peek().is_some_and(Token::starts_number) {
            self.number();
            if self.at_kind(K::Currency) {
                self.advance();
            }
        } else {
            self.advance();
        }
    }
    fn header(&mut self) {
        self.one(0);
        let kind = self.peek().map_or("", |t| t.text);
        self.one(1);
        match kind {
            "balance" => {
                self.one(2);
                self.capture(3, Self::number);
                if self.at("~") {
                    self.capture(4, |f| {
                        f.advance();
                        f.number();
                    });
                }
                self.one(5);
            }
            "price" => {
                self.one(2);
                self.capture(3, Self::number);
                self.one(4);
            }
            "open" => {
                self.one(2);
                if self.at_kind(K::Currency) {
                    self.capture(3, |f| {
                        f.advance();
                        while f.at(",") {
                            f.advance();
                            f.advance();
                        }
                    });
                }
                if self.at_kind(K::String) {
                    self.one(4);
                }
            }
            "custom" => {
                self.one(2);
                let mut i = 3;
                while self.peek().is_some() {
                    self.capture(i, Self::value);
                    i += 1;
                }
            }
            "close" | "commodity" => self.one(2),
            "pad" | "note" | "document" | "query" | "event" => {
                self.one(2);
                self.one(3);
            }
            _ => {
                let strings = self.tokens[self.next..]
                    .iter()
                    .filter(|t| t.kind == K::String)
                    .count();
                if strings == 2 {
                    self.one(2);
                }
                while self.at("|") {
                    self.advance();
                }
                if self.at_kind(K::String) {
                    self.one(3);
                }
            }
        }
    }
    fn posting(&mut self) {
        if !self.at_kind(K::Account) {
            self.one(0);
        }
        self.one(1);
        self.capture(2, Self::number);
        if self.at_kind(K::Currency) {
            self.one(3);
        }
        if self.at("{") || self.at("{{") {
            let close = if self.at("{{") { "}}" } else { "}" };
            self.capture(4, |f| {
                f.advance();
                f.until(close);
            });
        }
        if self.at("@") || self.at("@@") {
            self.one(5);
            self.capture(6, Self::number);
            if self.at_kind(K::Currency) {
                self.one(7);
            }
        }
    }
}

fn layout<'a>(tree: &'a Tree, source: &'a str) -> Vec<SourceLine<'a>> {
    let mut lines = Vec::new();
    let mut posting = None;
    for line in &tree.lines {
        let all = &tree.tokens[line.tokens.clone()];
        let tokens: Vec<_> = all
            .iter()
            .filter(|t| !matches!(t.kind, K::Space | K::Newline | K::Comment | K::Heading))
            .map(|t| {
                let range = t.span.start as usize..t.span.end as usize;
                Token {
                    kind: t.kind,
                    text: &source[range.clone()],
                    range,
                }
            })
            .collect();
        let Some(first) = tokens.first() else {
            continue;
        };
        let mut fields = Fields {
            tokens: &tokens,
            next: 0,
            fields: BTreeMap::new(),
        };
        let key = if !line.indented {
            fields.header();
            LineKey::Header
        } else if first.kind == K::Key {
            fields.advance();
            fields.capture(0, |f| f.next = f.tokens.len());
            LineKey::Meta(posting, first.text)
        } else if matches!(first.kind, K::Tag | K::Link) {
            LineKey::Annotations
        } else {
            fields.posting();
            let i = posting.map_or(0, |i| i + 1);
            posting = Some(i);
            LineKey::Posting(i)
        };
        let annotations = tokens[fields.next..]
            .iter()
            .filter(|t| matches!(t.kind, K::Tag | K::Link))
            .map(|t| (t.text, t.range.clone()))
            .collect();
        lines.push(SourceLine {
            key,
            fields: fields.fields,
            annotations,
            range: all[0].span.start as usize..all.last().unwrap().span.end as usize,
            content: first.range.start..tokens.last().unwrap().range.end,
            has_comment: all.iter().any(|t| t.kind == K::Comment),
        });
    }
    lines
}

type Patches = Vec<(Range<usize>, String)>;

fn cost_fields(source: &str, range: &Range<usize>) -> BTreeMap<usize, Range<usize>> {
    let tree = lex(source[range.clone()].as_bytes());
    let tokens: Vec<_> = tree
        .tokens
        .iter()
        .filter(|t| t.kind != K::Space)
        .map(|t| {
            let range = range.start + t.span.start as usize..range.start + t.span.end as usize;
            Token {
                kind: t.kind,
                text: &source[range.clone()],
                range,
            }
        })
        .collect();
    let mut f = Fields {
        tokens: &tokens,
        next: 0,
        fields: BTreeMap::new(),
    };
    let total = f.at("{{");
    f.advance();
    while let Some(token) = f.peek() {
        match token.kind {
            K::Date(_) => f.one(3),
            K::String => f.one(4),
            _ if f.at("*") => f.one(5),
            _ => {
                f.capture(usize::from(total), Fields::number);
                if f.at("#") {
                    f.advance();
                    f.capture(1, Fields::number);
                }
                if f.at_kind(K::Currency) {
                    f.one(2);
                }
            }
        }
        if !f.at(",") {
            break;
        }
        f.advance();
    }
    f.fields
}

fn replace_cost(
    raw: (&str, &Range<usize>),
    before: (&str, &Range<usize>),
    after: (&str, &Range<usize>),
    patches: &mut Patches,
) -> bool {
    let old_parts = cost_fields(before.0, before.1);
    let new_parts = cost_fields(after.0, after.1);
    let raw_parts = cost_fields(raw.0, raw.1);
    if !old_parts.keys().eq(new_parts.keys()) {
        let mut preserved = new_parts
            .iter()
            .filter_map(|(id, new)| {
                let old = old_parts.get(id)?;
                let raw_part = raw_parts.get(id)?;
                (before.0[old.clone()] == after.0[new.clone()]).then_some((new, raw_part))
            })
            .collect::<Vec<_>>();
        preserved.sort_by_key(|(part, _)| part.start);
        let mut replacement = String::new();
        let mut start = after.1.start;
        for (new, raw_part) in preserved {
            replacement.push_str(&after.0[start..new.start]);
            replacement.push_str(&raw.0[raw_part.clone()]);
            start = new.end;
        }
        replacement.push_str(&after.0[start..after.1.end]);
        patches.push((raw.1.clone(), replacement));
        return true;
    }
    let mut edits = Vec::new();
    for (id, old) in old_parts {
        let value = &after.0[new_parts[&id].clone()];
        if before.0[old] != *value {
            let Some(range) = raw_parts.get(&id) else {
                return false;
            };
            edits.push((range.clone(), value.to_owned()));
        }
    }
    patches.extend(edits);
    true
}

fn replace_line(
    source: &SourceLine<'_>,
    old: &SourceLine<'_>,
    new: &SourceLine<'_>,
    raw: &str,
    before: &str,
    after: &str,
    patches: &mut Patches,
) {
    let different_kind = old.key == LineKey::Header && {
        let kind = &before[old.fields[&1].clone()];
        let new_kind = &after[new.fields[&1].clone()];
        kind != new_kind && !(transaction_flag(kind) && transaction_flag(new_kind))
    };
    if different_kind {
        let start = source.fields[&1].start;
        let end = source.fields.values().last().unwrap().end;
        let body = new.fields[&1].start..new.fields.values().last().unwrap().end;
        patches.push((start..end, after[body].to_owned()));
    }
    for (&id, old_range) in &old.fields {
        if !different_kind || id == 0 {
            let value = new.fields.get(&id).map_or("", |r| &after[r.clone()]);
            if before[old_range.clone()] != *value {
                if let Some(range) = source.fields.get(&id) {
                    if matches!(old.key, LineKey::Posting(_))
                        && id == 4
                        && let Some(new_range) = new.fields.get(&id)
                        && replace_cost(
                            (raw, range),
                            (before, old_range),
                            (after, new_range),
                            patches,
                        )
                    {
                        continue;
                    }
                    patches.push((range.clone(), value.to_owned()));
                } else if !value.is_empty() {
                    insert_field(source, id, value, patches);
                }
            }
        }
    }
    if !different_kind {
        for (&id, range) in &new.fields {
            if !old.fields.contains_key(&id) {
                insert_field(source, id, &after[range.clone()], patches);
            }
        }
    }
}

fn insert_field(line: &SourceLine<'_>, id: usize, value: &str, patches: &mut Patches) {
    if let Some((_, following)) = line.fields.range(id..).next() {
        patches.push((following.start..following.start, format!("{value} ")));
    } else {
        let at = line
            .fields
            .values()
            .last()
            .map_or(line.content.end, |r| r.end);
        patches.push((at..at, format!(" {value}")));
    }
}

fn remove_line(line: &SourceLine<'_>, patches: &mut Patches) {
    let range = if line.has_comment {
        line.content.clone()
    } else {
        line.range.clone()
    };
    patches.push((range, String::new()));
}

fn postings(lines: &[SourceLine<'_>]) -> Vec<Range<usize>> {
    let mut postings: Vec<Range<usize>> = Vec::new();
    for line in lines {
        match line.key {
            LineKey::Posting(_) => postings.push(line.range.clone()),
            LineKey::Meta(Some(_), _) => postings.last_mut().unwrap().end = line.range.end,
            _ => {}
        }
    }
    postings
}

fn align_postings(old: &[SourceLine<'_>], new: &mut [SourceLine<'_>], before: &str, after: &str) {
    let old_postings = postings(old);
    let new_postings = postings(new);
    if old_postings.len() == new_postings.len() {
        return;
    }
    let equal = |a: &Range<usize>, b: &Range<usize>| before[a.clone()] == after[b.clone()];
    let prefix = old_postings
        .iter()
        .zip(&new_postings)
        .take_while(|(a, b)| equal(a, b))
        .count();
    let suffix = old_postings[prefix..]
        .iter()
        .rev()
        .zip(new_postings[prefix..].iter().rev())
        .take_while(|(a, b)| equal(a, b))
        .count();
    let old_tail = old_postings.len() - suffix;
    let new_tail = new_postings.len() - suffix;
    let aligned = |i| {
        if i >= new_tail {
            old_tail + i - new_tail
        } else if i >= old_tail {
            old_postings.len() + i - old_tail
        } else {
            i
        }
    };
    for line in new {
        match &mut line.key {
            LineKey::Posting(i) | LineKey::Meta(Some(i), _) => *i = aligned(*i),
            _ => {}
        }
    }
}

/// Compare canonical forms to find changed fields, then patch their original spans.
pub fn replace_changed_fields(
    parsed: &ParseResult,
    index: usize,
    before: &str,
    after: &str,
) -> Result<DirectiveEdit, EditError> {
    let full = &parsed.tree.bytes;
    let mut range = directive_range(parsed, index)?;
    if before == after {
        return Ok(edit(full, range.start..range.start, String::new()));
    }

    let ending = line_ending(full, range.start);
    let old_tree = lex(before.as_bytes());
    let new_tree = lex(after.as_bytes());
    let old = layout(&old_tree, before);
    let mut new = layout(&new_tree, after);
    if old.first().is_none_or(|line| !line.fields.contains_key(&1))
        || new.first().is_none_or(|line| !line.fields.contains_key(&1))
    {
        return Err(EditError);
    }
    align_postings(&old, &mut new, before, after);
    // The directive span ends before any trailing comment, even at EOF.
    range.end += full[range.end..]
        .iter()
        .position(|b| *b == b'\n')
        .map_or(full.len() - range.end, |end| end + 1);
    let source = std::str::from_utf8(&full[range.clone()]).map_err(|_| EditError)?;
    let raw_tree = lex(source.as_bytes());
    let raw = layout(&raw_tree, source);
    let old_by_key: BTreeMap<_, _> = old.iter().map(|l| (l.key, l)).collect();
    let new_by_key: BTreeMap<_, _> = new.iter().map(|l| (l.key, l)).collect();
    let raw_by_key: BTreeMap<_, _> = raw.iter().map(|l| (l.key, l)).collect();
    let mut patches = Vec::new();
    for line in &raw {
        if line.key == LineKey::Annotations {
            continue;
        }
        match (old_by_key.get(&line.key), new_by_key.get(&line.key)) {
            (Some(old), Some(new)) if std::ptr::eq(line, raw_by_key[&line.key]) => {
                replace_line(line, old, new, source, before, after, &mut patches);
            }
            (Some(_), None) => remove_line(line, &mut patches),
            _ => {}
        }
    }

    let old_annotations: BTreeMap<_, _> = old
        .iter()
        .flat_map(|l| l.annotations.iter().cloned())
        .collect();
    let new_annotations: BTreeMap<_, _> = new
        .iter()
        .flat_map(|l| l.annotations.iter().cloned())
        .collect();
    for line in &raw {
        let mut removed = 0;
        for (tag, at) in &line.annotations {
            if old_annotations.contains_key(tag) && !new_annotations.contains_key(tag) {
                patches.push((at.clone(), String::new()));
                removed += 1;
            }
        }
        if removed > 0
            && line.key == LineKey::Annotations
            && removed == line.annotations.len()
            && !line.has_comment
        {
            patches.truncate(patches.len() - removed);
            remove_line(line, &mut patches);
        }
    }
    if let Some(header) = raw.first() {
        let at = header.content.end;
        for tag in new_annotations
            .keys()
            .filter(|tag| !old_annotations.contains_key(*tag))
        {
            patches.push((at..at, format!(" {tag}")));
        }
    }

    let mut next_line = source.len();
    let mut anchors = Vec::with_capacity(new.len());
    for line in new.iter().rev() {
        anchors.push(next_line);
        if let Some(line) = raw_by_key.get(&line.key) {
            next_line = line.range.start;
        }
    }
    let mut needs_separator = !source.ends_with('\n')
        && !patches.iter().any(|(r, text)| {
            r.end == source.len()
                && r.start < r.end
                && text.is_empty()
                && source[..r.start].ends_with('\n')
        });
    for (line, point) in new.iter().zip(anchors.into_iter().rev()) {
        if old_by_key.contains_key(&line.key) {
            continue;
        }
        let text = edit_text(&after[line.range.clone()], ending);
        let prefix = if point == source.len() && needs_separator {
            needs_separator = false;
            ending
        } else {
            ""
        };
        patches.push((point..point, format!("{prefix}{text}{ending}")));
    }
    patches.sort_by_key(|(r, _)| (r.start, r.end));
    let mut rewritten = String::new();
    let mut at = 0;
    for (r, replacement) in patches {
        rewritten.push_str(source.get(at..r.start).ok_or(EditError)?);
        rewritten.push_str(&replacement);
        at = r.end;
    }
    rewritten.push_str(source.get(at..).ok_or(EditError)?);
    if !source.ends_with('\n') && rewritten.ends_with('\n') {
        rewritten.pop();
        if rewritten.ends_with('\r') {
            rewritten.pop();
        }
    }
    let mut prefix = source
        .bytes()
        .zip(rewritten.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !source.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let mut suffix = source[prefix..]
        .bytes()
        .rev()
        .zip(rewritten[prefix..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !source.is_char_boundary(source.len() - suffix) {
        suffix -= 1;
    }
    let range = range.start + prefix..range.end - suffix;
    let text = rewritten[prefix..rewritten.len() - suffix].to_owned();
    Ok(edit(full, range, text))
}
