//! Canonical comparison records for the baseline JSON protocol.

use serde_json::{Value as Json, json};
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path};
pub use superbean_engine::validate_accounts;
use superbean_syntax::ParseResult;
use superbean_types::{
    Amount, Cost, CostSpec, Date, Dated, Diagnostic, Entry, Field, Inventory, Metadata, Options,
    ParsedAmount, ParsedDirective, ParsedPosting, Position, Posting, PriceSpec, Source, Value,
    ValueType,
};

pub struct Canonical<'a> {
    root: &'a Path,
}

impl<'a> Canonical<'a> {
    pub fn new(entry_file: &'a Path) -> Self {
        Self {
            root: entry_file.parent().expect("entry file must have a parent"),
        }
    }

    fn path(&self, path: &str) -> String {
        let path = Path::new(path);
        if !path.has_root() {
            return path
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
        }
        let root = normalized_components(self.root);
        let target = normalized_components(path);
        let shared = root.iter().zip(&target).take_while(|(a, b)| a == b).count();
        let relative: Vec<_> = std::iter::repeat_n("..", root.len() - shared)
            .chain(target[shared..].iter().copied())
            .collect();
        if relative.is_empty() {
            ".".into()
        } else {
            relative.join("/")
        }
    }

    fn document_path(&self, filename: &str, source: &Source) -> String {
        let directory = Path::new(&*source.filename)
            .parent()
            .filter(|path| path.has_root())
            .unwrap_or(self.root);
        let path = directory.join(filename);
        self.path(&path.to_string_lossy())
    }

    pub fn metadata(&self, source: Option<&Source>, metadata: Option<&Metadata>) -> Json {
        if source.is_none() && metadata.is_none() {
            return Json::Null;
        }
        let mut pairs = Vec::new();
        if let Some(source) = source {
            let file = if source.generated && !Path::new(&*source.filename).has_root() {
                source.filename.to_string()
            } else {
                self.path(&source.filename)
            };
            pairs.push(json!(["filename", file]));
            pairs.push(json!(["lineno", source.line.to_string()]));
        }
        if let Some(metadata) = metadata {
            for (key, value) in metadata.iter() {
                let pair = json!([key, self.keyed_value(key, value)]);
                match (source, key) {
                    (Some(_), "filename") => pairs[0] = pair,
                    (Some(_), "lineno") => pairs[1] = pair,
                    _ => pairs.push(pair),
                }
            }
        }
        json!(pairs)
    }

    fn keyed_value(&self, key: &str, value: &Value) -> Json {
        match (key, value) {
            ("filename", Value::String(s)) => json!(self.path(s)),
            _ => self.value(value),
        }
    }

    pub fn value(&self, value: &Value) -> Json {
        match value {
            Value::String(s) | Value::Tag(s) | Value::Opaque { text: s, .. } => json!(s),
            Value::Account(a) => json!(a),
            Value::Currency(c) => json!(c),
            Value::Number(n) => json!(n),
            Value::Amount(a) => amount(a),
            Value::Date(d) => json!(d.to_string()),
            Value::Bool(b) => json!(b),
            Value::Null => Json::Null,
            Value::List(values) | Value::Tuple(values) => {
                Json::Array(values.iter().map(|v| self.value(v)).collect())
            }
            Value::Dict(metadata) => Json::Object(
                metadata
                    .iter()
                    .map(|(k, v)| (k.into(), self.keyed_value(k, v)))
                    .collect(),
            ),
        }
    }

    pub fn custom_value(&self, value: &ValueType) -> Json {
        json!({"type": "ValueType", "value": self.value(&value.value), "dtype": value.dtype})
    }

    pub fn parsed_posting(&self, posting: &ParsedPosting) -> Json {
        let price = posting.price.as_ref().map(|price| match price {
            PriceSpec::Unit(a) | PriceSpec::Total(a) => parsed_amount(a),
        });
        json!({
            "type": "Posting", "account": posting.account, "units": field(&posting.units, parsed_amount),
            "cost": posting.cost.as_ref().map(cost_spec), "price": price, "flag": posting.flag,
            "meta": self.metadata(posting.source.as_ref(), posting.meta.as_ref()),
        })
    }

    pub fn booked_posting(&self, posting: &Posting) -> Json {
        json!({
            "type": "Posting", "account": posting.account, "units": amount(&posting.units),
            "cost": posting.cost.as_ref().map(cost), "price": posting.price.as_ref().map(amount),
            "flag": posting.flag, "meta": self.metadata(posting.source.as_ref(), posting.meta.as_ref()),
        })
    }

    pub fn parsed_directive(&self, directive: &ParsedDirective) -> Json {
        self.directive(directive, |p| self.parsed_posting(p))
    }

    pub fn booked_directive(&self, directive: &superbean_types::Directive) -> Json {
        self.directive(directive, |p| self.booked_posting(p))
    }

    fn directive<P, S>(&self, directive: &Dated<P, S>, posting: impl Fn(&P) -> Json) -> Json {
        let mut record = match &directive.entry {
            Entry::Open {
                account,
                currencies,
                booking,
            } => {
                json!({"type": "Open", "account": account, "currencies": currencies, "booking": booking})
            }
            Entry::Close { account } => json!({"type": "Close", "account": account}),
            Entry::Commodity { currency } => json!({"type": "Commodity", "currency": currency}),
            Entry::Pad {
                account,
                source_account,
            } => {
                json!({"type": "Pad", "account": account, "source_account": source_account})
            }
            Entry::Balance {
                account,
                amount: units,
                tolerance,
                diff_amount,
            } => {
                json!({"type": "Balance", "account": account, "amount": amount(units),
                       "tolerance": tolerance, "diff_amount": diff_amount.as_ref().map(amount)})
            }
            Entry::Note {
                account,
                comment,
                tags,
                links,
            } => {
                json!({"type": "Note", "account": account, "comment": comment,
                       "tags": string_set(tags), "links": string_set(links)})
            }
            Entry::Document {
                account,
                filename,
                tags,
                links,
            } => {
                json!({"type": "Document", "account": account, "filename": self.document_path(filename, &directive.source),
                       "tags": string_set(tags), "links": string_set(links)})
            }
            Entry::Event {
                event_type,
                description,
            } => {
                json!({"type": "Event", "custom_type": event_type, "description": description})
            }
            Entry::Query { name, query_string } => {
                json!({"type": "Query", "name": name, "query_string": query_string})
            }
            Entry::Price {
                currency,
                amount: quote,
            } => {
                json!({"type": "Price", "currency": currency, "amount": amount(quote)})
            }
            Entry::Custom {
                custom_type,
                values,
            } => {
                let values: Vec<_> = values.iter().map(|v| self.custom_value(v)).collect();
                json!({"type": "Custom", "custom_type": custom_type, "values": (!values.is_empty()).then_some(values)})
            }
            Entry::Transaction(tx) => {
                let postings: Vec<_> = tx.postings.iter().map(posting).collect();
                json!({"type": "Transaction", "flag": tx.flag, "payee": tx.payee,
                       "narration": tx.narration, "tags": string_set(&tx.tags),
                       "links": string_set(&tx.links), "postings": postings})
            }
        };
        record["date"] = json!(directive.date.to_string());
        record["meta"] = self.metadata(Some(&directive.source), Some(&directive.meta));
        record
    }

    pub fn diagnostics(&self, diagnostics: &[Diagnostic]) -> Json {
        let mut indexes = HashMap::new();
        let mut groups: Vec<Vec<Json>> = Vec::new();
        let root = format!("{}/", self.root.display());
        for diagnostic in diagnostics {
            let source = &diagnostic.source;
            let file = if source.generated && !Path::new(&*source.filename).has_root() {
                source.filename.to_string()
            } else {
                self.path(&source.filename)
            };
            let line = source.line.to_string();
            let class = diagnostic.class();
            let key = (class, file.clone(), source.line);
            let i = *indexes.entry(key).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            let message = diagnostic
                .message
                .split("Traceback")
                .next()
                .unwrap_or_default();
            let message = message.trim().replace(&root, "");
            groups[i].push(json!({"file": file, "line": line, "class": class, "message": message}));
        }
        Json::Array(
            groups
                .into_iter()
                .flat_map(|mut group| {
                    group.sort_by_cached_key(|v| v["message"].to_string());
                    group
                })
                .collect(),
        )
    }

    pub fn parsed_file(&self, parsed: &ParseResult) -> Json {
        let mut result =
            self.parse_result(&parsed.directives, &parsed.options, &parsed.diagnostics);
        // The baseline keeps this option as text, even for non-integer values.
        for stmt in parsed.declarations.iter().rev() {
            if let superbean_syntax::Declaration::Option(key, value) = &stmt.declaration
                && key == "long_string_maxlines"
            {
                result["options"][key] = json!(value);
                break;
            }
        }
        result
    }

    pub fn parse_result(
        &self,
        directives: &[ParsedDirective],
        effective_options: &Options,
        diagnostics: &[Diagnostic],
    ) -> Json {
        let mut directives: Vec<_> = directives.iter().collect();
        // The baseline file API sorts on the directive date, kind and effective metadata line.
        directives.sort_by_cached_key(|d| {
            let (date, rank, line) = d.sort_key();
            let line = d
                .meta
                .iter()
                .find_map(|(key, value)| match (key, value) {
                    ("lineno", Value::Number(number)) => Some(number.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| line.to_string().parse().expect("integer line is a decimal"));
            (date, rank, line)
        });
        let directives: Vec<_> = directives
            .into_iter()
            .map(|d| self.parsed_directive(d))
            .collect();
        json!({
            "mode": "parse",
            "directives": directives,
            "options": options(effective_options),
            "errors": self.diagnostics(diagnostics),
            "inventory": {},
            "balances": {},
            "queries": [],
        })
    }
}

fn normalized_components(path: &Path) -> Vec<&str> {
    let mut result = Vec::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            Component::Normal(p) => result.push(p.to_str().expect("UTF-8 protocol path")),
            _ => {}
        }
    }
    result
}

fn optional_date(date: Option<Date>) -> Option<String> {
    date.map(|d| d.to_string())
}

fn field<T>(value: &Field<T>, known: impl FnOnce(&T) -> Json) -> Json {
    match value {
        Field::Known(v) => known(v),
        Field::Missing => json!({"missing": true}),
    }
}

fn string_set(values: &BTreeSet<String>) -> Vec<Json> {
    let mut result: Vec<_> = values.iter().map(|v| json!(v)).collect();
    result.sort_by_cached_key(Json::to_string);
    result
}

pub fn amount(a: &Amount) -> Json {
    json!({"type": "Amount", "number": a.number, "currency": a.currency})
}

pub fn parsed_amount(a: &ParsedAmount) -> Json {
    json!({"type": "Amount", "number": field(&a.number, |v| json!(v)),
           "currency": field(&a.currency, |v| json!(v))})
}

pub fn cost_spec(c: &CostSpec) -> Json {
    json!({
        "type": "CostSpec",
        "number_per": field(&c.number_per, |v| json!(v)),
        "number_total": c.number_total.as_ref().map(|v| field(v, |v| json!(v))),
        "currency": field(&c.currency, |v| json!(v)), "date": optional_date(c.date),
        "label": c.label, "merge": c.merge,
    })
}

pub fn cost(c: &Cost) -> Json {
    json!({"type": "Cost", "number": c.number, "currency": c.currency,
           "date": optional_date(c.date), "label": c.label})
}

pub fn position(p: &Position) -> Json {
    json!({"type": "Position", "units": amount(&p.units), "cost": p.cost.as_ref().map(cost)})
}

pub fn inventory(inventory: &Inventory) -> Json {
    let mut result: Vec<_> = inventory.iter().map(position).collect();
    result.sort_by_cached_key(Json::to_string);
    Json::Array(result)
}

pub fn options(options: &Options) -> Json {
    let mut public = json!(options);
    let fields = public.as_object_mut().expect("options record");
    for key in [
        "filename",
        "include",
        "commodities",
        "dcontext",
        "input_hash",
        "plugin",
    ] {
        fields.remove(key);
    }
    fields.insert(
        "long_string_maxlines".into(),
        json!(options.long_string_maxlines.to_string()),
    );
    public
}

impl Canonical<'_> {
    pub fn booked(
        &self,
        mode: &str,
        entries: &[superbean_types::Directive],
        errors: &[Diagnostic],
        opts: &Options,
        long_string: Option<&str>,
        partial: &[superbean_booking::Unresolved],
    ) -> Result<Json, String> {
        let mut inventory_map = serde_json::Map::new();
        let mut balances = serde_json::Map::new();
        let tree =
            superbean_booking::realization::realize(entries, []).map_err(|e| e.to_string())?;
        for node in tree.accounts(false) {
            if !node.postings.iter().any(|a| a.posting.is_some()) {
                continue;
            }
            let mut units = Inventory::default();
            for p in node.balance.iter() {
                units
                    .add_amount(p.units.clone(), None)
                    .map_err(|e| e.to_string())?;
            }
            inventory_map.insert(node.account.to_string(), inventory(&node.balance));
            balances.insert(node.account.to_string(), inventory(&units));
        }
        let mut directives: Vec<_> = entries.iter().map(|d| self.booked_directive(d)).collect();
        for u in partial {
            let Some(i) = entries.iter().position(|d| {
                d.source == u.transaction && matches!(d.entry, Entry::Transaction(_))
            }) else {
                continue;
            };
            let p = self.parsed_posting(&u.posting);
            if u.booked {
                if let Some(post) = directives[i]["postings"].get_mut(u.index) {
                    post["price"] = p["price"].clone();
                }
                continue;
            }
            for (map, cost) in [
                (&mut inventory_map, p["cost"].clone()),
                (&mut balances, Json::Null),
            ] {
                let items = map
                    .entry(u.posting.account.to_string())
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                    .unwrap();
                items.push(json!({"type":"Position","cost":cost,"units":p["units"]}));
                items.sort_by_cached_key(Json::to_string);
            }
            let posts = directives[i]["postings"].as_array_mut().unwrap();
            posts.insert(u.index.min(posts.len()), p);
        }
        let mut public = options(opts);
        if let Some(v) = long_string {
            public["long_string_maxlines"] = json!(v);
        }
        Ok(
            json!({"mode":mode,"directives":directives,"errors":self.diagnostics(errors),"options":public,"inventory":inventory_map,"balances":balances,"queries":[]}),
        )
    }
}
