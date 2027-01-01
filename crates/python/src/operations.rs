use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use superbean_booking::Unresolved;
use superbean_engine::{Cancel, Child, Failure, Load, Request, Step, pipeline, plugins};
use superbean_plugin::{Body, File, PluginState};
use superbean_syntax::Kind;
use superbean_types::{
    Account, Booking, Diagnostic, Directive, Entry, ErrorCode, Inventory, Options, ParsedDirective,
    PriceSpec, ProcessingMode, RelatedEntry, Severity, Source, Value as LedgerValue,
};

type Io<'a> = dyn FnMut(Body) -> Result<Body> + 'a;
type Result<T> = std::result::Result<T, String>;

pub fn dispatch(input: Value, io: &mut Io<'_>) -> Result<Value> {
    match input["op"].as_str() {
        Some("parse") => parse(&input, io),
        Some("load") => load(&input, io),
        Some("book") => book(&input),
        Some("run") => run(&input, io),
        other => Err(format!("Unknown bridge operation {other:?}")),
    }
}

fn decode<T: DeserializeOwned>(value: &Value) -> Result<T> {
    T::deserialize(value).map_err(|e| e.to_string())
}

fn optional<T: DeserializeOwned + Default>(value: &Value) -> Result<T> {
    if value.is_null() {
        Ok(T::default())
    } else {
        decode(value)
    }
}

fn encode(value: impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn options_map(value: &Value) -> Result<Options> {
    let mut defaults = encode(Options::default())?;
    if let Some(map) = value.as_object() {
        let fields = defaults
            .as_object_mut()
            .expect("options serialize as a map");
        for (key, value) in map {
            if let Some(field) = fields.get_mut(key) {
                *field = value.clone();
            }
        }
    }
    decode(&defaults)
}

fn text(value: &Value) -> Result<&str> {
    value.as_str().ok_or_else(|| "Expected a string".into())
}

fn bytes(value: &Value) -> Result<Vec<u8>> {
    match value.as_str() {
        Some(text) => Ok(text.as_bytes().to_vec()),
        None => decode(value),
    }
}

fn read(io: &mut Io<'_>, path: &str) -> Result<Vec<u8>> {
    match io(Body::Read(path.into()))? {
        Body::Contents(data) => Ok(data),
        Body::FileError(error) => Err(error),
        _ => Err("Expected a file response".into()),
    }
}

fn list(io: &mut Io<'_>, path: &str) -> Result<Vec<Child>> {
    match io(Body::List(path.into()))? {
        Body::Directory(names) => Ok(names
            .into_iter()
            .map(|mut name| Child {
                directory: name.ends_with('/') && name.pop().is_some(),
                name,
            })
            .collect()),
        Body::FileError(error) => Err(error),
        _ => Err("Expected a directory response".into()),
    }
}

type DocumentFolders = BTreeMap<String, BTreeSet<String>>;
fn exists(io: &mut Io<'_>, path: &str, folders: &mut DocumentFolders) -> Result<bool> {
    let (directory, name) = path.rsplit_once('/').unwrap_or(("/", path));
    let directory = if directory.is_empty() { "/" } else { directory };
    if let Some(files) = folders.get(directory) {
        return Ok(name.is_empty() || files.contains(name));
    }
    match io(Body::List(directory.into()))? {
        Body::Directory(children) => {
            let files = folders.entry(directory.to_owned()).or_default();
            files.extend(children.into_iter().map(|mut name| {
                if name.ends_with('/') {
                    name.pop();
                }
                name
            }));
            return Ok(name.is_empty() || files.contains(name));
        }
        Body::FileError(_) => {}
        _ => return Err("Expected a directory response".into()),
    }
    match io(Body::Read(path.into()))? {
        Body::Contents(_) => Ok(true),
        Body::FileError(_) => Ok(false),
        _ => Err("Expected a file response".into()),
    }
}

fn enabled(value: &Value) -> bool {
    value.as_bool() == Some(true)
}

fn source_bytes(input: &Value, io: &mut Io<'_>) -> Result<Vec<u8>> {
    let source = &input["source"];
    if enabled(&input["file"]) {
        read(io, text(source)?)
    } else {
        bytes(source)
    }
}

fn parse(input: &Value, io: &mut Io<'_>) -> Result<Value> {
    let data = source_bytes(input, io)?;
    let opts = &input["options"];
    let report_name = opts["report_filename"].as_str().or_else(|| {
        if enabled(&input["file"]) {
            input["source"].as_str()
        } else {
            None
        }
    });
    let mut parsed =
        superbean_syntax::parse(report_name.unwrap_or("<string>"), &data, Default::default());
    superbean_engine::validate_accounts(&mut parsed);
    let offset = opts["report_firstline"]
        .as_i64()
        .unwrap_or(1)
        .saturating_sub(1);
    let shift = |source: &mut Source| source.line = source.line.saturating_add(offset);
    let cwd = opts["cwd"].as_str().unwrap_or("/");
    for directive in &mut parsed.directives {
        shift(&mut directive.source);
        match &mut directive.entry {
            Entry::Transaction(tx) => {
                for posting in &mut tx.postings {
                    if let Some(source) = &mut posting.source {
                        shift(source);
                    }
                }
            }
            Entry::Document { filename, .. } => {
                let report_path = path_join(cwd, &directive.source.filename);
                *filename = path_join(parent(&report_path), filename);
            }
            _ => {}
        }
    }
    for diagnostic in &mut parsed.diagnostics {
        shift(&mut diagnostic.source);
    }
    Ok(json!([
        parsed.directives,
        parsed.diagnostics,
        parsed.options
    ]))
}

fn path_join(base: &str, path: &str) -> String {
    let mut parts = Vec::new();
    for part in (if path.starts_with('/') { "" } else { base })
        .split('/')
        .chain(path.split('/'))
    {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    format!("/{}", parts.join("/"))
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("/", |(parent, _)| parent)
}

fn load(input: &Value, io: &mut Io<'_>) -> Result<Value> {
    let sources: Vec<(Value, bool)> = if let Some(batch) = input["source"].get("batch") {
        decode(batch)?
    } else {
        vec![(input["source"].clone(), enabled(&input["file"]))]
    };
    let cwd = input["options"]["cwd"].as_str().unwrap_or("/");
    let mut paths = Vec::with_capacity(sources.len());
    let mut virtual_files = BTreeMap::new();
    for (index, (source, file)) in sources.into_iter().enumerate() {
        if file {
            paths.push(path_join(cwd, text(&source)?));
        } else {
            let path = if index == 0 {
                "/<string>".into()
            } else {
                format!("/<string:{index}>")
            };
            virtual_files.insert(path.clone(), bytes(&source)?);
            paths.push(path);
        }
    }
    let first_path = paths.first().map_or("/<string>", String::as_str).to_owned();
    let request = Request::new(&first_path, ["/"]);
    let mut load = Load::for_worker(
        request,
        paths,
        virtual_files.keys().cloned().collect(),
        cwd.into(),
        optional(&input["options"]["auto"])?,
    );
    let mut folders = DocumentFolders::new();
    loop {
        match load.step() {
            Step::Done(snapshot) => {
                let entries = merge_unresolved(snapshot.entries(), snapshot.unresolved())?;
                let mut options = encode(snapshot.options())?;
                options["pythonpath"] = json!(snapshot.pythonpath());
                return Ok(json!([entries, snapshot.errors(), options]));
            }
            Step::Failed(failure) => return Err(failed(failure)),
            Step::NeedFile { id, path } => {
                let data = match virtual_files.remove(&path) {
                    Some(data) => Ok(data),
                    None => read(io, &path).and_then(|data| {
                        if path.ends_with(".asc")
                            || path.ends_with(".gpg")
                            || path == first_path && enabled(&input["options"]["encrypted"])
                        {
                            decrypt(&data)
                        } else {
                            Ok(data)
                        }
                    }),
                };
                load.resume_file(id, data.map(Into::into)).map_err(failed)?;
            }
            Step::NeedDirectory { id, path } => {
                load.resume_directory(id, list(io, &path)).map_err(failed)?;
            }
            Step::NeedExists { id, path } => {
                load.resume_exists(id, exists(io, &path, &mut folders))
                    .map_err(failed)?;
            }
            Step::NeedPlugin { mut message } => {
                folders.clear();
                message.body = match io(message.body) {
                    Ok(body) => body,
                    Err(message) => Body::Failure {
                        message,
                        traceback: String::new(),
                    },
                };
                load.resume_plugin(message).map_err(failed)?;
            }
        }
    }
}

fn decrypt(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut command = Command::new("gpg")
        .args(["--batch", "--decrypt"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Cannot start gpg: {error}"))?;
    let mut input = command.stdin.take().expect("piped stdin");
    let (written, output) = std::thread::scope(|scope| {
        let writer = scope.spawn(move || input.write_all(data));
        let output = command.wait_with_output();
        (writer.join().expect("gpg input thread"), output)
    });
    let output = output.map_err(|error| format!("Cannot wait for gpg: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "gpg failed: {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    written.map_err(|error| format!("Cannot write to gpg: {error}"))?;
    Ok(output.stdout)
}

fn failed(failure: Failure) -> String {
    format!("Ledger operation failed: {failure:?}")
}

fn book(input: &Value) -> Result<Value> {
    let entries: Vec<ParsedDirective> = decode(&input["entries"])?;
    let options = options_map(&input["options"])?;
    let balances: BTreeMap<Account, Inventory> = optional(&input["initial_balances"])?;
    let methods: BTreeMap<Account, Booking> = optional(&input["methods"])?;
    let result = superbean_booking::book_seeded(&entries, &options, &balances, &methods)
        .map_err(|e| format!("Cannot seed booking inventories: {e:?}"))?;
    Ok(json!([
        merge_unresolved(&result.directives, &result.unresolved)?,
        result.diagnostics,
    ]))
}

fn merge_unresolved(entries: &[Directive], unresolved: &[Unresolved]) -> Result<Vec<Value>> {
    let mut by_source = BTreeMap::new();
    for missing in unresolved {
        by_source
            .entry((
                &missing.transaction.filename,
                missing.transaction.line,
                missing.transaction.generated,
            ))
            .or_insert_with(Vec::new)
            .push(missing);
    }
    entries
        .iter()
        .map(|entry| {
            let mut value = encode(entry)?;
            let Some(missing) = by_source.get(&(
                &entry.source.filename,
                entry.source.line,
                entry.source.generated,
            )) else {
                return Ok(value);
            };
            let Entry::Transaction(tx) = &entry.entry else {
                return Ok(value);
            };
            let mut postings = tx.postings.iter().map(encode).collect::<Result<Vec<_>>>()?;
            for missing in missing {
                if missing.booked {
                    let price = missing.posting.price.as_ref().map(|price| match price {
                        PriceSpec::Unit(amount) | PriceSpec::Total(amount) => amount,
                    });
                    if let Some(posting) = postings.get_mut(missing.index) {
                        posting["unresolved_price"] = encode(price)?;
                    }
                } else {
                    postings.insert(missing.index.min(postings.len()), encode(&missing.posting)?);
                }
            }
            value["entry"]["Transaction"]["postings"] = encode(postings)?;
            Ok(value)
        })
        .collect()
}

fn diagnostic(code: ErrorCode, source: Source, message: String) -> Diagnostic {
    Diagnostic {
        code,
        source,
        message,
        plugin_class: None,
        severity: Severity::Error,
        entry: None,
    }
}

fn run(input: &Value, io: &mut Io<'_>) -> Result<Value> {
    let name = text(&input["name"])?;
    let args = &input["args"];
    let cwd = input["kwargs"]["cwd"].as_str().unwrap_or("/");
    match name {
        "beancount.parser.lexer.lex_iter" | "beancount.parser.lexer.lex_iter_string" => {
            let file = enabled(&input["file"]);
            let source = if file {
                text(&args[0])?
            } else {
                input["kwargs"]["report_filename"].as_str().unwrap_or("")
            };
            let bytes = if file {
                read(io, source)?
            } else {
                bytes(&args[0])?
            };
            return lex(source, &bytes);
        }
        "beancount.ops.documents.find_documents" => {
            let mut state = state(&Value::Null, &Value::Null)?;
            let accounts: Option<BTreeSet<Account>> = decode(&args[2])?;
            let input = text(&args[1])?;
            let base = path_join(cwd, input);
            scan_documents(
                &mut state,
                &path_join(parent(&base), text(&args[0])?),
                &Source::file(input, 0),
                accounts.as_ref(),
                enabled(&args[3]),
                io,
            )?;
            return pair(state);
        }
        _ => {}
    }
    let transform = name == "beancount.loader.run_transformations";
    let mut state = state(&args[0], &args[if transform { 2 } else { 1 }])?;
    let cancel = Cancel::default();
    match name {
        "beancount.loader.run_transformations" => {
            state.diagnostics = optional(&args[1])?;
            let mut config = state.options.plugin.clone();
            let default = state.options.plugin_processing_mode == ProcessingMode::Default;
            if default {
                let auto: Vec<(String, Option<String>)> = optional(&input["kwargs"]["auto"])?;
                config.extend(auto);
                process_documents(&mut state, cwd, io)?;
                verify_documents(&mut state, cwd, io)?;
                state.entries.sort_by_key(Directive::sort_key);
            }
            for (module, config) in config {
                transform_plugin(&mut state, module, config, cwd, io)?;
            }
            if default {
                pipeline::pad(&mut state, &cancel).map_err(failed)?;
                state.entries.sort_by_key(Directive::sort_key);
                pipeline::balance(&mut state, &cancel).map_err(failed)?;
            }
        }
        "beancount.ops.documents.process_documents" => process_documents(&mut state, cwd, io)?,
        "beancount.ops.documents.verify_document_files_exist" => {
            verify_documents(&mut state, cwd, io)?
        }
        "beancount.ops.pad.pad" => pipeline::pad(&mut state, &cancel).map_err(failed)?,
        "beancount.ops.balance.check" => pipeline::balance(&mut state, &cancel).map_err(failed)?,
        _ => {
            if let Some(check) = name.strip_prefix("beancount.ops.validation.validate_") {
                let group = match check {
                    "open_close" => 0,
                    "active_accounts" => 1,
                    "currency_constraints" => 2,
                    "duplicate_balances" => 3,
                    "duplicate_commodities" => 4,
                    "documents_paths" => 5,
                    "check_transaction_balances" => 6,
                    _ => return Err(format!("Unknown validation {check}")),
                };
                let mut groups =
                    pipeline::validation_groups(&state, &cancel, &[]).map_err(failed)?;
                return encode(std::mem::take(&mut groups[group]));
            }
            let plugin =
                native_operation(name).ok_or_else(|| format!("Unknown bridge operation {name}"))?;
            let config = args[2].as_str().or(input["kwargs"]["config"].as_str());
            let (entries, errors) = pipeline::apply_plugin(
                plugin,
                name.rsplit_once('.').unwrap().0,
                state.entries,
                &mut state.options,
                config,
            )?;
            state.entries = entries;
            state.diagnostics = errors;
        }
    }
    pair(state)
}

fn native_operation(name: &str) -> Option<plugins::Native> {
    let (module, function) = name.rsplit_once('.')?;
    let expected = match module.strip_prefix("beancount.plugins.")? {
        "auto_accounts" => "auto_insert_open",
        "check_closing" => "check_closing",
        "check_drained" => "check_drained",
        "close_tree" => "close_tree",
        "coherent_cost" => "validate_coherent_cost",
        "currency_accounts" => "insert_currency_trading_postings",
        "implicit_prices" => "add_implicit_prices",
        "leafonly" => "validate_leaf_only",
        "noduplicates" => "validate_no_duplicates",
        "nounused" => "validate_unused_accounts",
        "sellgains" => "validate_sell_gains",
        "unique_prices" => "validate_unique_prices",
        _ => return None,
    };
    if function == expected {
        plugins::lookup(module)
    } else {
        None
    }
}

fn state(entries: &Value, options: &Value) -> Result<PluginState> {
    Ok(PluginState {
        entries: optional(entries)?,
        options: options_map(options)?,
        diagnostics: Vec::new(),
    })
}

fn pair(state: PluginState) -> Result<Value> {
    encode((state.entries, state.diagnostics))
}

fn transform_plugin(
    state: &mut PluginState,
    module: String,
    config: Option<String>,
    cwd: &str,
    io: &mut Io<'_>,
) -> Result<()> {
    let cancel = Cancel::default();
    match module.as_str() {
        "beancount.ops.documents" | "beancount.ops.pad" | "beancount.ops.balance"
            if config.is_some() =>
        {
            state.diagnostics.push(diagnostic(
                ErrorCode::Plugin,
                Source::plugin("<load>", 0),
                format!("{module} takes no configuration"),
            ));
        }
        "beancount.ops.documents" => {
            process_documents(state, cwd, io)?;
            verify_documents(state, cwd, io)?;
        }
        "beancount.ops.pad" => pipeline::pad(state, &cancel).map_err(failed)?,
        "beancount.ops.balance" => pipeline::balance(state, &cancel).map_err(failed)?,
        _ => {
            if let plugins::Resolution::Native(plugin) =
                plugins::resolve(&module, config.as_deref())
            {
                let mut options = state.options.clone();
                match pipeline::apply_plugin(
                    plugin,
                    &module,
                    state.entries.clone(),
                    &mut options,
                    config.as_deref(),
                ) {
                    Ok((entries, errors)) => {
                        state.entries = entries;
                        state.options = options;
                        state.diagnostics.extend(errors);
                    }
                    Err(message) => state.diagnostics.push(diagnostic(
                        ErrorCode::Plugin,
                        Source::plugin("<load>", 0),
                        message,
                    )),
                }
            } else {
                match io(Body::Run(Box::new(superbean_plugin::Request {
                    module,
                    config,
                    files: Vec::<File>::new(),
                    state: state.clone(),
                })))? {
                    Body::Success(next) => *state = *next,
                    Body::Failure { message, traceback } => state.diagnostics.push(diagnostic(
                        ErrorCode::Plugin,
                        Source::plugin("<load>", 0),
                        format!("{message}\n{traceback}"),
                    )),
                    _ => return Err("Expected a plugin response".into()),
                }
            }
        }
    }
    state.entries.sort_by_key(Directive::sort_key);
    Ok(())
}

fn process_documents(state: &mut PluginState, cwd: &str, io: &mut Io<'_>) -> Result<()> {
    let mut accounts = BTreeSet::new();
    for entry in &state.entries {
        match &entry.entry {
            Entry::Transaction(tx) => {
                accounts.extend(tx.postings.iter().map(|p| p.account.clone()))
            }
            Entry::Pad {
                account,
                source_account,
            } => {
                accounts.extend([account.clone(), source_account.clone()]);
            }
            Entry::Open { account, .. }
            | Entry::Close { account }
            | Entry::Note { account, .. }
            | Entry::Document { account, .. }
            | Entry::Balance { account, .. } => {
                accounts.insert(account.clone());
            }
            _ => {}
        }
    }
    let filename = state.options.filename.as_deref().unwrap_or("<string>");
    let source = Source::file(filename, 0);
    let base = path_join(cwd, filename);
    for dir in state.options.documents.clone() {
        scan_documents(
            state,
            &path_join(parent(&base), &dir),
            &source,
            Some(&accounts),
            false,
            io,
        )?;
    }
    Ok(())
}

fn scan_documents(
    state: &mut PluginState,
    root: &str,
    source: &Source,
    accounts: Option<&BTreeSet<Account>>,
    strict: bool,
    io: &mut Io<'_>,
) -> Result<()> {
    let mut pending = vec![(root.to_owned(), String::new())];
    let mut budget = 10_000;
    while let Some((path, account)) = pending.pop() {
        if budget == 0 {
            return Err("Document directory limit exceeded".into());
        }
        budget -= 1;
        let mut children = match list(io, &path) {
            Ok(children) => children,
            Err(_) if account.is_empty() => {
                state.diagnostics.push(diagnostic(
                    ErrorCode::Document,
                    source.clone(),
                    format!("Document root '{root}' does not exist"),
                ));
                continue;
            }
            Err(reason) => {
                state.diagnostics.push(diagnostic(
                    ErrorCode::Document,
                    source.clone(),
                    format!("Cannot list {path}: {reason}"),
                ));
                continue;
            }
        };
        let mut directories = Vec::new();
        children.sort_by(|a, b| a.name.cmp(&b.name));
        for child in children {
            if matches!(child.name.as_str(), "" | "." | "..") || child.name.contains(['/', '\0']) {
                return Err("Invalid directory child".into());
            }
            let filename = path_join(&path, &child.name);
            if child.directory {
                let next = if account.is_empty() {
                    child.name
                } else {
                    format!("{account}:{}", child.name)
                };
                // Strict find_documents also diagnoses files in other accounts.
                if strict || accounts.is_none_or(|a| pipeline::document_directory(a, &next)) {
                    directories.push((filename, next));
                }
            } else if !account.is_empty() {
                if !document_account(&account) || child.name.len() <= 10 {
                    continue;
                }
                let allowed = accounts
                    .is_none_or(|accounts| accounts.contains(&Account::from(account.as_str())));
                if allowed {
                    pipeline::document(state, source, &account, filename, &child.name);
                } else if strict
                    && child.name.get(..10).is_some_and(|prefix| {
                        prefix.bytes().enumerate().all(|(index, byte)| {
                            if matches!(index, 4 | 7) {
                                byte == b'-'
                            } else {
                                byte.is_ascii_digit()
                            }
                        })
                    })
                    && let Some(accounts) = accounts
                {
                    let relation = if account
                        .char_indices()
                        .any(|(end, _)| accounts.contains(&Account::from(&account[..end])))
                    {
                        Some("child")
                    } else if accounts
                        .range(Account::from(account.as_str())..)
                        .next()
                        .is_some_and(|a| a.as_str().starts_with(&account))
                    {
                        Some("parent")
                    } else {
                        None
                    };
                    if let Some(relation) = relation {
                        state.diagnostics.push(diagnostic(
                            ErrorCode::Document,
                            source.clone(),
                            format!(
                                "Document '{}' found in {relation} account {account}",
                                child.name
                            ),
                        ));
                    }
                }
            }
        }
        pending.extend(directories.into_iter().rev());
    }
    Ok(())
}

fn document_account(account: &str) -> bool {
    account.contains(':')
        && account.split(':').enumerate().all(|(index, part)| {
            part.chars()
                .next()
                .is_some_and(|c| c.is_uppercase() || index > 0 && c.is_numeric())
                && part.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
}

fn verify_documents(state: &mut PluginState, cwd: &str, io: &mut Io<'_>) -> Result<()> {
    let mut folders = DocumentFolders::new();
    for entry in &mut state.entries {
        if let Entry::Document { filename, .. } = &mut entry.entry {
            *filename = path_join(parent(&path_join(cwd, &entry.source.filename)), filename);
            if !exists(io, filename, &mut folders)? {
                let mut error = diagnostic(
                    ErrorCode::Document,
                    entry.source.clone(),
                    format!("File does not exist: \"{filename}\""),
                );
                error.entry = Some(RelatedEntry::Booked(Box::new(entry.clone())));
                state.diagnostics.push(error);
            }
        }
    }
    Ok(())
}

fn lex(filename: &str, bytes: &[u8]) -> Result<Value> {
    let tree = superbean_syntax::lex(bytes);
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let mut bol = true;
    for token in tree.tokens {
        let start = token.span.start as usize;
        let end = token.span.end as usize;
        let raw = &bytes[start..end];
        let text = String::from_utf8_lossy(raw);
        let line = token
            .line
            .saturating_add(raw.iter().filter(|&&c| c == b'\n').count() as u32);
        let mut extra = None;
        let (name, value, raw) = match token.kind {
            Kind::Newline => ("EOL", None, &b"\n"[..]),
            Kind::Space if bol && !matches!(bytes.get(end), None | Some(b'\n' | b'\r')) => {
                ("INDENT", None, raw)
            }
            Kind::Space | Kind::Comment | Kind::Heading => {
                bol = false;
                continue;
            }
            Kind::Date(d) => ("DATE", Some(LedgerValue::Date(d)), raw),
            Kind::String => (
                "STRING",
                Some(LedgerValue::String(decode_string(&text))),
                raw,
            ),
            Kind::Number => match text.replace(',', "").parse() {
                Ok(number) => ("NUMBER", Some(LedgerValue::Number(number)), raw),
                Err(_) => ("error", None, raw),
            },
            Kind::Account => ("ACCOUNT", Some(LedgerValue::String(text.into())), raw),
            Kind::Currency if raw.len() == 1 => ("CAPITAL", None, raw),
            Kind::Currency => ("CURRENCY", Some(LedgerValue::String(text.into())), raw),
            Kind::Link => ("LINK", Some(LedgerValue::String(text[1..].into())), raw),
            Kind::Tag => ("TAG", Some(LedgerValue::String(text[1..].into())), raw),
            Kind::Key => {
                extra = Some(json!(["COLON", line, [b':'], null]));
                (
                    "KEY",
                    Some(LedgerValue::String(text[..text.len() - 1].into())),
                    &raw[..raw.len() - 1],
                )
            }
            Kind::Keyword => {
                let name = match text.as_ref() {
                    "TRUE" | "FALSE" => "BOOL".into(),
                    "NULL" => "NONE".into(),
                    _ => text.to_ascii_uppercase(),
                };
                output.push(json!([name, line, raw, null]));
                bol = false;
                continue;
            }
            Kind::Symbol => (superbean_syntax::symbol_name(&text), None, raw),
            Kind::Invalid => ("error", None, raw),
        };
        bol = token.kind == Kind::Newline;
        output.push(json!([name, line, raw, value]));
        output.extend(extra);
        if name == "error" {
            diagnostics.push(diagnostic(
                ErrorCode::Lexer,
                Source::file(filename, line),
                superbean_syntax::invalid_token(raw),
            ));
        }
    }
    Ok(json!([output, diagnostics]))
}

fn decode_string(text: &str) -> String {
    let mut chars = text[1..text.len() - 1].chars();
    let mut decoded = String::new();
    while let Some(c) = chars.next() {
        decoded.push(if c == '\\' {
            match chars.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('f') => '\x0c',
                Some('b') => '\x08',
                Some(c) => c,
                None => break,
            }
        } else {
            c
        });
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_io(body: Body) -> Result<Body> {
        panic!("Unexpected host request: {body:?}");
    }

    #[test]
    fn py_3_check_drained_uses_balance_sheet_roots() {
        let good = include_str!("../../../tests/ledgers/python/PY-3-good.bean");
        let bad = include_str!("../../../tests/ledgers/python/PY-3-bad.bean");
        let clean = dispatch(json!({"op": "load", "source": good}), &mut no_io).unwrap();
        let reported = dispatch(json!({"op": "load", "source": bad}), &mut no_io).unwrap();
        assert_eq!(clean[1], json!([]));
        let assertions: Vec<_> = reported[0]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["entry"]["Balance"]["account"].as_str())
            .collect();
        assert_eq!(
            assertions,
            ["Financial:Wallet", "Debt:Card", "Capital:Fund"]
        );
        assert_eq!(reported[1].as_array().unwrap().len(), 3);
    }

    #[test]
    fn py_4_coherent_cost_points_to_costed_entry() {
        let good = include_str!("../../../tests/ledgers/python/PY-4-good.bean");
        let bad = include_str!("../../../tests/ledgers/python/PY-4-bad.bean");
        let clean = dispatch(json!({"op": "load", "source": good}), &mut no_io).unwrap();
        let reported = dispatch(json!({"op": "load", "source": bad}), &mut no_io).unwrap();
        assert_eq!(clean[1], json!([]));
        assert_eq!(reported[1].as_array().unwrap().len(), 1);
        let error = &reported[1][0];
        assert_eq!(error["plugin_class"], "CoherentCostError");
        assert_eq!(error["source"]["line"], 12);
        assert_eq!(error["entry"]["Booked"]["date"], json!([2021, 2, 19]));
    }

    #[test]
    fn group_1_multiple_auto_postings_report_the_original_transaction() {
        let source = include_str!("../../../tests/ledgers/booking/GROUP-1-bad.bean");
        let output = dispatch(json!({"op": "load", "source": source}), &mut no_io).unwrap();
        let error = &output[1][0];
        assert_eq!(error["code"], "categorization");
        assert_eq!(
            error["message"],
            "You may not have more than one auto-posting per currency"
        );
        assert!(error["entry"]["Parsed"]["entry"]["Transaction"].is_object());
    }

    #[test]
    fn lex_1_lexer_preserves_decimal_scale_and_reports_bad_grouping() {
        let output = dispatch(
            json!({
                "op": "run", "name": "beancount.parser.lexer.lex_iter_string",
                "args": ["1,234.50 ; comment\n12,34.50\r\n"],
            }),
            &mut no_io,
        )
        .unwrap();
        assert_eq!(
            output[0],
            json!([
                ["NUMBER", 1, b"1,234.50", {"Number": "1234.50"}],
                ["EOL", 2, [10], null],
                ["error", 2, b"12,34.50", null],
                ["EOL", 3, [10], null],
            ])
        );
        assert_eq!(
            output[1][0]["source"],
            json!({"filename": "", "line": 2, "generated": false})
        );
        assert_eq!(output[1][0]["message"], "Invalid token: '12,34.50'");
    }

    #[test]
    fn pipe_10_booking_retains_incomplete_total_cost_posting() {
        let parsed = dispatch(
            json!({"op": "parse", "source": "2020-01-01 * \"Buy\"\n  Assets:Stocks HOOL {{100 USD}}\n  Assets:Cash -100 USD\n"}),
            &mut no_io,
        ).unwrap();
        assert_eq!(parsed[1], json!([]));
        let output = dispatch(
            json!({"op": "book", "entries": parsed[0], "options": parsed[2]}),
            &mut no_io,
        )
        .unwrap();
        let postings = &output[0][0]["entry"]["Transaction"]["postings"];
        assert_eq!(postings[0]["units"]["Known"]["number"], "Missing");
        assert_eq!(postings[1]["units"]["number"], "-100");
        assert_eq!(output[1][0]["code"], "interpolation");
    }

    #[test]
    fn doc_1_worker_directory_replies_preserve_child_types() {
        let mut load = Load::new(Request::new("/ledger.bean", ["/"]));
        let Step::NeedFile { id, .. } = load.step() else {
            panic!("ledger file needed")
        };
        load.resume_file(id, Ok(b"plugin \"probe\"\n".to_vec().into()))
            .unwrap();
        let Step::NeedPlugin { mut message } = load.step() else {
            panic!("plugin needed")
        };
        message.body = Body::List("/docs".into());
        load.resume_plugin(message).unwrap();
        let Step::NeedDirectory { id, path } = load.step() else {
            panic!("directory needed")
        };
        assert_eq!(path, "/docs");
        load.resume_directory(
            id,
            Ok(vec![
                Child {
                    name: "Assets".into(),
                    directory: true,
                },
                Child {
                    name: "notes.pdf".into(),
                    directory: false,
                },
            ]),
        )
        .unwrap();
        let Step::NeedPlugin { message } = load.step() else {
            panic!("plugin reply needed")
        };
        assert_eq!(
            message.body,
            Body::Directory(vec!["Assets/".into(), "notes.pdf".into()])
        );
    }

    #[test]
    fn pipe_3_worker_load_sorts_between_plugins_and_uses_host_files() {
        let mut calls = Vec::new();
        let output = dispatch(
            json!({
                "op": "load", "options": {"cwd": "/virtual", "auto": [["auto", null]]},
                "source": "include \"child.bean\"\nplugin \"first\"\nplugin \"second\"\n2024-01-01 open Assets:First\n",
            }),
            &mut |body| match body {
                Body::Read(path) => {
                    assert_eq!(path, "/virtual/child.bean");
                    Ok(Body::Contents(b"2024-01-01 open Assets:Child\n".to_vec()))
                }
                Body::Run(req) => {
                    calls.push(req.module.clone());
                    let mut state = req.state;
                    if req.module == "first" {
                        state.entries.reverse();
                    } else {
                        assert!(state.entries.is_sorted_by_key(Directive::sort_key));
                    }
                    Ok(Body::Success(Box::new(state)))
                }
                _ => no_io(body),
            },
        )
        .unwrap();
        assert_eq!(calls, ["first", "second", "auto"]);
        assert_eq!(output[0].as_array().unwrap().len(), 2);
        assert_eq!(output[1], json!([]));
        assert_eq!(output[2]["include"], json!(["/virtual/child.bean"]));
    }

    #[test]
    fn file_2_worker_skips_unrelated_folders_except_in_strict_mode() {
        for strict in [false, true] {
            let mut state = PluginState {
                entries: vec![],
                diagnostics: vec![],
                options: Options::default(),
            };
            let mut visited = false;
            scan_documents(
                &mut state,
                "/docs",
                &Source::file("main", 0),
                Some(&[Account::from("Assets:BankAccount")].into()),
                strict,
                &mut |body| match body {
                    Body::List(p) if p == "/docs" => Ok(Body::Directory(vec!["Assets/".into()])),
                    Body::List(p) if p == "/docs/Assets" => {
                        Ok(Body::Directory(vec!["Bank/".into()]))
                    }
                    Body::List(_) => {
                        visited = true;
                        Ok(Body::Directory(vec!["2020-01-01.pdf".into()]))
                    }
                    _ => panic!(),
                },
            )
            .unwrap();
            assert_eq!(visited, strict);
            assert_eq!(state.diagnostics.len(), usize::from(strict));
        }
    }

    #[test]
    fn safe_4_worker_reports_failed_document_subdirectory() {
        let mut state = PluginState {
            entries: vec![],
            diagnostics: vec![],
            options: Options::default(),
        };
        scan_documents(
            &mut state,
            "/docs",
            &Source::file("main", 0),
            None,
            false,
            &mut |body| match body {
                Body::List(path) if path == "/docs" => Ok(Body::Directory(vec!["Assets/".into()])),
                Body::List(_) => Ok(Body::FileError("denied".into())),
                _ => panic!(),
            },
        )
        .unwrap();
        assert!(
            state
                .diagnostics
                .iter()
                .any(|d| d.message.contains("/docs/Assets") && d.message.contains("denied"))
        );
    }
    #[test]
    fn safe_9_worker_checks_a_document_folder_once() {
        let text = format!(
            "2000-01-01 open Assets:A\n{}",
            (0..100)
                .map(|n| format!("2000-01-02 document Assets:A \"/docs/{n}\"\n"))
                .collect::<String>()
        );
        let mut lists = 0;
        let result = dispatch(json!({"op":"load","source":text}), &mut |body| match body {
            Body::List(_) => {
                lists += 1;
                Ok(Body::Directory((0..99).map(|n| n.to_string()).collect()))
            }
            _ => panic!(),
        })
        .unwrap();
        assert_eq!(result[1].as_array().unwrap().len(), 1);
        assert_eq!(lists, 1);
    }
}
