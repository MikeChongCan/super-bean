//! Compact transport between the Rust worker and the Python runner.
use serde::{Deserialize, Serialize, Serializer, ser::SerializeSeq};
use superbean_plugin::{Body, File, PluginState, Request};
use superbean_types::{Diagnostic, Directive, Entry, Options, Posting};

#[derive(Serialize)]
struct RunnerRequest<'a> {
    module: &'a str,
    config: &'a Option<String>,
    files: &'a [File],
    state: State<'a>,
}

#[derive(Serialize)]
struct State<'a> {
    entries: Entries<'a>,
    options: &'a Options,
}

struct Entries<'a>(&'a [Directive]);

impl Serialize for Entries<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut entries = serializer.serialize_seq(Some(self.0.len()))?;
        for entry in self.0 {
            if let Entry::Transaction(transaction) = &entry.entry {
                entries.serialize_element(&(
                    &entry.source,
                    entry.span,
                    &entry.meta,
                    entry.date,
                    transaction.flag,
                    &transaction.payee,
                    &transaction.narration,
                    &transaction.tags,
                    &transaction.links,
                    PackedPostings(&transaction.postings),
                ))?;
            } else {
                entries.serialize_element(entry)?;
            }
        }
        entries.end()
    }
}

#[derive(Serialize)]
struct PackedPostings<'a>(#[serde(serialize_with = "packed_postings")] &'a [Posting]);

fn packed_postings<S: Serializer>(postings: &[Posting], serializer: S) -> Result<S::Ok, S::Error> {
    let mut rows = serializer.serialize_seq(Some(postings.len()))?;
    for posting in postings {
        rows.serialize_element(&(
            &posting.account,
            &posting.units.number,
            &posting.units.currency,
            &posting.cost,
            &posting.price,
            posting.flag,
            &posting.meta,
            &posting.source,
            posting.span,
        ))?;
    }
    rows.end()
}

pub fn request_json(request: &Request) -> Result<String, serde_json::Error> {
    serde_json::to_string(&RunnerRequest {
        module: &request.module,
        config: &request.config,
        files: &request.files,
        state: State {
            entries: Entries(&request.state.entries),
            options: &request.state.options,
        },
    })
}

#[derive(Deserialize)]
enum ReplyEntry {
    Full(Directive),
    ReusePostings(usize, Directive),
    TransactionFields(usize, char, Option<String>, String),
}

#[derive(Deserialize)]
struct Reply {
    entries: Vec<ReplyEntry>,
    options: Options,
    diagnostics: Vec<Diagnostic>,
}

pub fn decode_reply(mut previous: PluginState, output: &str) -> Result<Body, String> {
    let reply: Reply = serde_json::from_str(output).map_err(|error| error.to_string())?;
    let mut originals: Vec<_> = previous.entries.into_iter().map(Some).collect();
    let entries = reply
        .entries
        .into_iter()
        .map(|entry| match entry {
            ReplyEntry::Full(entry) => Ok(entry),
            ReplyEntry::TransactionFields(index, flag, payee, narration) => {
                let Some(mut entry) = originals.get_mut(index).and_then(Option::take) else {
                    return Err("Invalid transaction reference");
                };
                let Entry::Transaction(tx) = &mut entry.entry else {
                    return Err("Expected a transaction");
                };
                tx.flag = flag;
                tx.payee = payee;
                tx.narration = narration;
                Ok(entry)
            }
            ReplyEntry::ReusePostings(index, mut entry) => {
                if let Entry::Transaction(new) = &mut entry.entry
                    && new.postings.is_empty()
                    && let Some(Directive {
                        entry: Entry::Transaction(old),
                        ..
                    }) = originals.get_mut(index).and_then(Option::take)
                    && !old.postings.is_empty()
                {
                    // Each source can be consumed once. Duplicates use Full.
                    new.postings = old.postings;
                    Ok(entry)
                } else {
                    Err("Invalid transaction posting reference")
                }
            }
        })
        .collect::<Result<_, _>>()?;
    previous.diagnostics.extend(reply.diagnostics);
    Ok(Body::Success(Box::new(PluginState {
        entries,
        options: reply.options,
        diagnostics: previous.diagnostics,
    })))
}
