use std::{collections::HashMap, sync::Arc};
use superbean_types::{Date, Directive, Entry, ParsedDirective, ParsedPosting, Span};

/// The position and identity of the directive in the parser's source order.
#[derive(Clone, Debug)]
pub struct SourceDirective {
    pub path: Arc<str>,
    pub index: usize,
    pub span: Span,
    date: Date,
    kind: Kind,
    line: i64,
}

impl SourceDirective {
    pub fn matches(&self, directive: &ParsedDirective) -> bool {
        self.path == directive.source.filename
            && self.span == directive.span
            && self.date == directive.date
            && self.kind == Kind::of(&directive.entry)
            && self.line == directive.source.line
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Open,
    Close,
    Commodity,
    Balance,
    Pad,
    Note,
    Document,
    Event,
    Price,
    Query,
    Custom,
    Transaction,
}

impl Kind {
    fn of<P>(entry: &Entry<P>) -> Self {
        match entry {
            Entry::Open { .. } => Self::Open,
            Entry::Close { .. } => Self::Close,
            Entry::Commodity { .. } => Self::Commodity,
            Entry::Balance { .. } => Self::Balance,
            Entry::Pad { .. } => Self::Pad,
            Entry::Note { .. } => Self::Note,
            Entry::Document { .. } => Self::Document,
            Entry::Event { .. } => Self::Event,
            Entry::Price { .. } => Self::Price,
            Entry::Query { .. } => Self::Query,
            Entry::Custom { .. } => Self::Custom,
            Entry::Transaction(_) => Self::Transaction,
        }
    }
}

type Location = (Arc<str>, u64);

#[derive(Default)]
pub(crate) struct Provenance {
    locations: HashMap<Location, Option<SourceDirective>>,
}

fn location(entry: &Directive) -> Option<Location> {
    (!entry.source.generated).then_some((entry.source.filename.clone(), entry.span?.start))
}

impl Provenance {
    pub(crate) fn record(&mut self, path: &str, parsed: &[ParsedDirective]) {
        let path = Arc::<str>::from(path);
        for (index, directive) in parsed.iter().enumerate() {
            self.locations
                .entry((directive.source.filename.clone(), directive.span.start))
                .and_modify(|value| *value = None)
                .or_insert_with(|| {
                    Some(SourceDirective {
                        path: path.clone(),
                        index,
                        span: directive.span,
                        date: directive.date,
                        kind: Kind::of::<ParsedPosting>(&directive.entry),
                        line: directive.source.line,
                    })
                });
        }
    }

    fn get(&self, directive: &Directive, key: &Location) -> Option<&SourceDirective> {
        let origin = self.locations.get(key)?.as_ref()?;
        (Some(origin.span) == directive.span
            && origin.date == directive.date
            && origin.kind == Kind::of(&directive.entry)
            && origin.line == directive.source.line)
            .then_some(origin)
    }

    pub(crate) fn accept_worker(&mut self, before: &[Directive], after: &mut [Directive]) {
        let prior: HashMap<_, _> = before
            .iter()
            .filter_map(|entry| {
                let key = location(entry)?;
                self.get(entry, &key)?;
                Some((key, entry))
            })
            .collect();
        let mut matches = HashMap::<_, usize>::new();
        for entry in after.iter() {
            if let Some(key) = location(entry)
                && prior.get(&key).is_some_and(|old| *old == entry)
            {
                *matches.entry(key).or_default() += 1;
            }
        }
        for entry in after {
            let verified = location(entry).is_some_and(|key| {
                matches.get(&key) == Some(&1) && prior.get(&key).is_some_and(|old| *old == entry)
            });
            if !verified {
                entry.span = None;
            }
        }
        self.locations.retain(|key, _| matches.get(key) == Some(&1));
    }

    pub(crate) fn origins(&self, entries: &[Directive]) -> Vec<Option<SourceDirective>> {
        let mut by_location = HashMap::new();
        for (i, entry) in entries.iter().enumerate() {
            if let Some(key) = location(entry)
                && self.get(entry, &key).is_some()
            {
                by_location
                    .entry(key)
                    .and_modify(|prior| *prior = None)
                    .or_insert(Some(i));
            }
        }
        let mut origins = vec![None; entries.len()];
        for (key, i) in by_location {
            if let Some(i) = i {
                origins[i] = self.locations.get(&key).cloned().flatten();
            }
        }
        origins
    }
}
